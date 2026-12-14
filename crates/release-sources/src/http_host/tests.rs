// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::convert::Infallible;
use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use http::header::ACCEPT;
use http::{Request, Response, StatusCode};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use openssl::pkey::{PKey, Private};
use openssl::ssl::{SslAcceptor, SslMethod, SslStream};
use openssl::x509::X509;
use openssl::x509::store::X509StoreBuilder;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::*;
use crate::connector::PlainConnector;
use crate::testing::{build_bytes, build_self_signed_certificate};

const ECHOED: [http::HeaderName; 5] = [RANGE, IF_NONE_MATCH, ACCEPT, USER_AGENT, AUTHORIZATION];

const USER_AGENT_SENT: HeaderValue = HeaderValue::from_static("updater-test");

fn build_echo_response(request: &Request<Incoming>) -> Response<Full<Bytes>> {
    let lines: Vec<&str> = ECHOED
        .iter()
        .map(|name| {
            request
                .headers()
                .get(name)
                .map_or("-", |value| value.to_str().unwrap())
        })
        .collect();
    Response::new(Full::new(Bytes::from(lines.join("\n"))))
}

fn build_redirect_response(location: &str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::new()));
    *response.status_mut() = StatusCode::FOUND;
    let _no_earlier = response
        .headers_mut()
        .insert(LOCATION, HeaderValue::from_str(location).unwrap());
    response
}

struct LoopbackServer {
    origin: Url,
    accepting: JoinHandle<()>,
}

impl LoopbackServer {
    async fn start(
        answer: impl Fn(&Request<Incoming>) -> Response<Full<Bytes>> + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let answer = Arc::new(answer);
        let accepting = tokio::spawn(async move {
            loop {
                let (stream, _peer) = listener.accept().await.unwrap();
                let answer = Arc::clone(&answer);
                let service = service_fn(move |request| {
                    let response = answer(&request);
                    async move { Ok::<_, Infallible>(response) }
                });
                let _served_until_the_client_closes = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            }
        });
        Self { origin, accepting }
    }

    fn build_address(&self, path: &str) -> Url {
        self.origin.join(path).unwrap()
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

fn build_plain_client(read_timeout: Duration) -> HttpClient<PlainConnector> {
    HttpClient::new(PlainConnector, USER_AGENT_SENT, read_timeout)
}

async fn read_body_bytes(response: HostResponse) -> Vec<u8> {
    let chunks: Vec<_> = response.body.collect().await;
    chunks
        .into_iter()
        .flat_map(|chunk| chunk.unwrap().to_vec())
        .collect()
}

async fn read_echoed_fields(request: HostRequest<'_>) -> Vec<String> {
    let response = build_plain_client(READ_TIMEOUT).get(request).await.unwrap();
    assert_eq!(response.status, StatusCode::OK);
    String::from_utf8(read_body_bytes(response).await)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn a_range_request_for_a_file_names_its_last_byte() {
    let server = LoopbackServer::start(build_echo_response).await;
    let address = server.build_address("file");
    let lines = read_echoed_fields(HostRequest {
        range: Some(10..20),
        ..HostRequest::file(&address)
    })
    .await;
    assert_eq!(lines, ["bytes=10-19", "-", "-", "updater-test", "-"]);
}

#[tokio::test]
async fn a_request_sends_the_fields_of_its_caller_and_its_entity_tag() {
    let server = LoopbackServer::start(build_echo_response).await;
    let address = server.build_address("file");
    let lines = read_echoed_fields(HostRequest {
        entity_tag: Some("\"tag\""),
        fields: HeaderMap::from_iter([(ACCEPT, HeaderValue::from_static("application/x-test"))]),
        ..HostRequest::file(&address)
    })
    .await;
    assert_eq!(
        lines,
        ["-", "\"tag\"", "application/x-test", "updater-test", "-"]
    );
}

fn with_credentials(address: &Url) -> HostRequest<'_> {
    HostRequest {
        fields: HeaderMap::from_iter([(AUTHORIZATION, HeaderValue::from_static("Bearer secret"))]),
        ..HostRequest::file(address)
    }
}

#[tokio::test]
async fn a_redirect_within_the_origin_keeps_the_credentials() {
    let server = LoopbackServer::start(|request| match request.uri().path() {
        "/moved" => build_redirect_response("/file"),
        _ => build_echo_response(request),
    })
    .await;
    let address = server.build_address("moved");
    let lines = read_echoed_fields(with_credentials(&address)).await;
    assert_eq!(lines[4], "Bearer secret");
}

#[tokio::test]
async fn a_redirect_to_another_origin_drops_the_credentials() {
    let other = LoopbackServer::start(build_echo_response).await;
    let target = other.build_address("file").to_string();
    let server = LoopbackServer::start(move |_request| build_redirect_response(&target)).await;
    let address = server.build_address("moved");
    let lines = read_echoed_fields(with_credentials(&address)).await;
    assert_eq!(lines, ["-", "-", "-", "updater-test", "-"]);
}

#[tokio::test]
async fn a_loop_of_redirects_is_refused() {
    let server = LoopbackServer::start(|_request| build_redirect_response("/loop")).await;
    let address = server.build_address("loop");
    assert!(matches!(
        build_plain_client(READ_TIMEOUT)
            .get(HostRequest::file(&address))
            .await,
        Err(RequestFailure::Transfer(TransferFailure::ClientRefused))
    ));
}

#[tokio::test]
async fn a_response_that_stops_sending_breaks_off_as_a_failed_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = Url::parse(&format!("http://{}/file", listener.local_addr().unwrap())).unwrap();
    let (stalled, stall) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (mut stream, _peer) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        let _request_len = stream.read(&mut request).await.unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\nfive.")
            .await
            .unwrap();
        let _closed_by_the_test = stall.await;
    });
    let response = build_plain_client(Duration::from_millis(100))
        .get(HostRequest::file(&address))
        .await
        .unwrap();

    let chunks: Vec<_> = response.body.collect().await;

    assert!(matches!(
        chunks.last(),
        Some(Err(TransferFailure::Connection))
    ));
    drop(stalled);
    server.await.unwrap();
}

async fn reply_once(reply: &'static [u8]) -> (Url, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = Url::parse(&format!("http://{}/file", listener.local_addr().unwrap())).unwrap();
    let serving = tokio::spawn(async move {
        let (mut stream, _peer) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        let _request_len = stream.read(&mut request).await.unwrap();
        stream.write_all(reply).await.unwrap();
    });
    (address, serving)
}

#[tokio::test]
async fn a_response_that_ends_before_its_length_breaks_off_as_a_failed_connection() {
    let (address, serving) =
        reply_once(b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\nfive.").await;
    let response = build_plain_client(READ_TIMEOUT)
        .get(HostRequest::file(&address))
        .await
        .unwrap();

    let chunks: Vec<_> = response.body.collect().await;

    assert!(matches!(
        chunks.last(),
        Some(Err(TransferFailure::Connection))
    ));
    serving.await.unwrap();
}

#[tokio::test]
async fn a_response_that_the_client_cannot_read_is_refused() {
    let (address, serving) = reply_once(b"HTTP/1.1 two hundred\r\n\r\n").await;
    assert!(matches!(
        build_plain_client(READ_TIMEOUT)
            .get(HostRequest::file(&address))
            .await,
        Err(RequestFailure::Transfer(TransferFailure::ClientRefused))
    ));
    serving.await.unwrap();
}

fn build_trust_roots(certificate: &X509) -> TrustRoots {
    let mut store = X509StoreBuilder::new().unwrap();
    store.add_cert(certificate.clone()).unwrap();
    TrustRoots(store.build())
}

fn serve_tls_once(
    key: &PKey<Private>,
    certificate: &X509,
    conversation: impl FnOnce(&mut SslStream<std::net::TcpStream>) + Send + 'static,
) -> (u16, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut acceptor = SslAcceptor::mozilla_intermediate(SslMethod::tls()).unwrap();
    acceptor.set_private_key(key).unwrap();
    acceptor.set_certificate(certificate).unwrap();
    let acceptor = acceptor.build();
    let serving = std::thread::spawn(move || {
        let (tcp, _peer) = listener.accept().unwrap();
        if let Ok(mut tls) = acceptor.accept(tcp) {
            conversation(&mut tls);
        }
    });
    (port, serving)
}

fn read_request(tls: &mut SslStream<std::net::TcpStream>) {
    let mut request = Vec::new();
    let mut arrived = [0; 1024];
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        let len = tls.read(&mut arrived).unwrap();
        assert_ne!(len, 0, "the client closed before its request ended");
        request.extend_from_slice(&arrived[..len]);
    }
}

fn reply_and_close(tls: &mut SslStream<std::net::TcpStream>, body: &[u8]) {
    read_request(tls);
    write!(
        tls,
        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    tls.write_all(body).unwrap();
    let _close_notify_sent_or_client_gone = tls.shutdown();
}

fn build_tls_client(trusted: &X509) -> HttpClient<TlsConnector> {
    HttpClient::new(
        TlsConnector::new(build_trust_roots(trusted)).unwrap(),
        USER_AGENT_SENT,
        READ_TIMEOUT,
    )
}

fn build_tls_address(port: u16) -> Url {
    Url::parse(&format!("https://localhost:{port}/file")).unwrap()
}

async fn get_over_tls(
    trusted: &X509,
    served: (&PKey<Private>, &X509),
) -> Result<Vec<u8>, RequestFailure> {
    let (port, serving) = serve_tls_once(served.0, served.1, |tls| {
        reply_and_close(tls, b"hello");
    });
    let response = build_tls_client(trusted)
        .get(HostRequest::file(&build_tls_address(port)))
        .await;
    let body = match response {
        Ok(response) => Ok(read_body_bytes(response).await),
        Err(failure) => Err(failure),
    };
    serving.join().unwrap();
    body
}

#[tokio::test]
async fn a_host_with_a_trusted_certificate_for_its_name_is_read_over_tls() {
    let (key, certificate) = build_self_signed_certificate("localhost");
    assert_eq!(
        get_over_tls(&certificate, (&key, &certificate))
            .await
            .unwrap(),
        b"hello"
    );
}

#[tokio::test]
async fn a_host_with_a_certificate_of_other_roots_is_refused() {
    let (key, certificate) = build_self_signed_certificate("localhost");
    let (_, other) = build_self_signed_certificate("localhost");
    assert!(matches!(
        get_over_tls(&other, (&key, &certificate)).await,
        Err(RequestFailure::Transfer(TransferFailure::ClientRefused))
    ));
}

#[tokio::test]
async fn a_host_with_a_trusted_certificate_for_another_name_is_refused() {
    let (key, certificate) = build_self_signed_certificate("otherhost");
    assert!(matches!(
        get_over_tls(&certificate, (&key, &certificate)).await,
        Err(RequestFailure::Transfer(TransferFailure::ClientRefused))
    ));
}

#[tokio::test]
async fn a_plain_address_is_refused_by_the_tls_client() {
    let server = LoopbackServer::start(build_echo_response).await;
    let (_, certificate) = build_self_signed_certificate("localhost");
    assert!(matches!(
        build_tls_client(&certificate)
            .get(HostRequest::file(&server.build_address("file")))
            .await,
        Err(RequestFailure::Transfer(TransferFailure::ClientRefused))
    ));
}

#[tokio::test]
async fn a_long_body_written_in_records_arrives_whole_over_tls() {
    let (key, certificate) = build_self_signed_certificate("localhost");
    let body = build_bytes(1 << 20, 7);
    let sent = body.clone();
    let (port, serving) = serve_tls_once(&key, &certificate, move |tls| {
        read_request(tls);
        write!(
            tls,
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n",
            sent.len()
        )
        .unwrap();
        for record in sent.chunks(4096) {
            tls.write_all(record).unwrap();
        }
        let _close_notify_sent_or_client_gone = tls.shutdown();
    });
    let response = build_tls_client(&certificate)
        .get(HostRequest::file(&build_tls_address(port)))
        .await
        .unwrap();
    assert!(read_body_bytes(response).await == body, "the body differs");
    serving.join().unwrap();
}

#[tokio::test]
async fn a_second_request_reuses_the_tls_connection_of_the_first() {
    let (key, certificate) = build_self_signed_certificate("localhost");
    let (port, serving) = serve_tls_once(&key, &certificate, |tls| {
        for body in ["first", "second"] {
            read_request(tls);
            write!(
                tls,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        let _close_notify_sent_or_client_gone = tls.shutdown();
    });
    let client = build_tls_client(&certificate);
    let address = build_tls_address(port);
    for expected in ["first", "second"] {
        let response = client.get(HostRequest::file(&address)).await.unwrap();
        assert_eq!(read_body_bytes(response).await, expected.as_bytes());
    }
    serving.join().unwrap();
}

#[tokio::test]
async fn a_host_that_closes_the_connection_inside_the_body_breaks_off_as_a_failed_connection() {
    let (key, certificate) = build_self_signed_certificate("localhost");
    let (port, serving) = serve_tls_once(&key, &certificate, |tls| {
        read_request(tls);
        tls.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\nfive.")
            .unwrap();
    });
    let response = build_tls_client(&certificate)
        .get(HostRequest::file(&build_tls_address(port)))
        .await
        .unwrap();

    let chunks: Vec<_> = response.body.collect().await;

    assert!(matches!(
        chunks.last(),
        Some(Err(TransferFailure::Connection))
    ));
    serving.join().unwrap();
}

#[tokio::test]
async fn a_host_that_sends_a_corrupted_record_and_closes_the_connection_is_refused() {
    let (key, certificate) = build_self_signed_certificate("localhost");
    let (port, serving) = serve_tls_once(&key, &certificate, |tls| {
        read_request(tls);
        let application_data_header = [0x17, 0x03, 0x03, 0x00, 0x40];
        tls.get_mut().write_all(&application_data_header).unwrap();
        tls.get_mut().write_all(&[0xab; 0x40]).unwrap();
    });

    let response = build_tls_client(&certificate)
        .get(HostRequest::file(&build_tls_address(port)))
        .await;

    assert!(matches!(
        response,
        Err(RequestFailure::Transfer(TransferFailure::ClientRefused))
    ));
    serving.join().unwrap();
}

struct PlainHttpHost(HttpClient<PlainConnector>);

impl Host for PlainHttpHost {
    fn get<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>> {
        self.0.get(request)
    }
}

#[tokio::test]
async fn a_redirect_to_an_unconsented_host_is_refused_before_contacting_it() {
    let target_hits = Arc::new(AtomicUsize::new(0));
    let hits = Arc::clone(&target_hits);
    let other = LoopbackServer::start(move |request| {
        let _previous = hits.fetch_add(1, Ordering::SeqCst);
        build_echo_response(request)
    })
    .await;
    let target_port = other.origin.port().unwrap();
    let target = format!("http://localhost:{target_port}/file");
    let server = LoopbackServer::start(move |_request| build_redirect_response(&target)).await;
    let address = server.build_address("moved");
    let gated = crate::AllowedHosts::new(
        Arc::new(PlainHttpHost(build_plain_client(READ_TIMEOUT))),
        StockHost::parse_set(["127.0.0.1"]),
    );

    let result = gated.get(HostRequest::file(&address)).await;

    assert_eq!(
        result.err(),
        Some(RequestFailure::HostNotAllowed(
            StockHost::parse("localhost").unwrap()
        ))
    );
    assert_eq!(target_hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_redirect_to_another_allowed_host_succeeds() {
    let other =
        LoopbackServer::start(|_request| Response::new(Full::new(Bytes::from_static(b"ok")))).await;
    let target_port = other.origin.port().unwrap();
    let target = format!("http://localhost:{target_port}/file");
    let server = LoopbackServer::start(move |_request| build_redirect_response(&target)).await;
    let address = server.build_address("moved");
    let gated = crate::AllowedHosts::new(
        Arc::new(PlainHttpHost(build_plain_client(READ_TIMEOUT))),
        StockHost::parse_set(["127.0.0.1", "localhost"]),
    );

    let response = gated.get(HostRequest::file(&address)).await.unwrap();

    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(read_body_bytes(response).await, b"ok");
}

#[tokio::test]
async fn untrusted_self_signed_cert_captures_exact_details_and_pinned_retry_succeeds() {
    let (key, certificate) = build_self_signed_certificate("localhost");
    let (_, other_root) = build_self_signed_certificate("unrelated-ca");
    let expected_der = certificate.to_der().unwrap();
    let expected_sha256 = sha256::Sha256Digest::of(&expected_der);

    let (port, serving) = serve_tls_once(&key, &certificate, |tls| {
        reply_and_close(tls, b"strict-fail");
    });
    let address = build_tls_address(port);
    let strict_host = HttpHost::new("updater-test", build_trust_roots(&other_root)).unwrap();
    let failure = strict_host
        .get_detailed(HostRequest::file(&address))
        .await
        .err()
        .unwrap();
    serving.join().unwrap();

    let captured = match failure {
        DetailedRequestFailure::UntrustedCertificate {
            host,
            port: cert_port,
            certificate,
        } => {
            assert_eq!(host, "localhost");
            assert_eq!(cert_port, port);
            certificate
        }
        DetailedRequestFailure::Request(other) => {
            panic!("expected untrusted certificate, got {other:?}");
        }
    };
    assert_eq!(captured.der, expected_der);
    assert_eq!(captured.sha256, expected_sha256);
    assert!(captured.is_self_signed);
    assert!(captured.subject.contains("CN=localhost"));
    assert!(captured.issuer.contains("CN=localhost"));
    assert_ne!(captured.not_before, "");
    assert_ne!(captured.not_after, "");

    let (retry_port, retry_serving) = serve_tls_once(&key, &certificate, |tls| {
        reply_and_close(tls, b"pinned-ok");
    });
    let retry_address = build_tls_address(retry_port);
    let pinned = PinnedCertificate::for_url(&retry_address, captured.der).unwrap();
    let pinned_host = strict_host.with_pinned(pinned).unwrap();
    let response = pinned_host
        .get_detailed(HostRequest::file(&retry_address))
        .await
        .unwrap();
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(read_body_bytes(response).await, b"pinned-ok");
    retry_serving.join().unwrap();
}

#[tokio::test]
async fn pinned_cert_rejects_mitm_certificate_swap_on_same_origin() {
    let (_, accepted_cert) = build_self_signed_certificate("localhost");
    let (mitm_key, mitm_cert) = build_self_signed_certificate("localhost");
    let (_, other_root) = build_self_signed_certificate("unrelated-ca");

    let (port, serving) = serve_tls_once(&mitm_key, &mitm_cert, |tls| {
        reply_and_close(tls, b"mitm");
    });
    let address = Url::parse(&format!(
        "https://localhost:{port}/d/secret-token-should-not-leak/ota.zip"
    ))
    .unwrap();
    let pinned = PinnedCertificate::for_url(&address, accepted_cert.to_der().unwrap()).unwrap();
    let host = HttpHost::new("updater-test", build_trust_roots(&other_root))
        .unwrap()
        .with_pinned(pinned)
        .unwrap();

    let result = host.get_detailed(HostRequest::remote_file(&address)).await;
    assert!(matches!(
        result,
        Err(DetailedRequestFailure::Request(RequestFailure::Transfer(
            TransferFailure::ClientRefused
        )))
    ));
    serving.join().unwrap();

    let (port2, serving2) = serve_tls_once(&mitm_key, &mitm_cert, |tls| {
        reply_and_close(tls, b"mitm");
    });
    let address2 = Url::parse(&format!(
        "https://localhost:{port2}/d/secret-token-should-not-leak/ota.zip"
    ))
    .unwrap();
    let pinned2 = PinnedCertificate::for_url(&address2, accepted_cert.to_der().unwrap()).unwrap();
    let host2 = HttpHost::new("updater-test", build_trust_roots(&other_root))
        .unwrap()
        .with_pinned(pinned2)
        .unwrap();
    let inspected = crate::inspect_remote_ota_zip(&host2, address2.as_str(), "panther").await;
    match inspected {
        crate::RemoteOtaInspection::Problem(problem) => {
            assert_eq!(problem.failure, TransferFailure::ClientRefused);
            assert_eq!(
                problem.address.to_string(),
                format!("https://localhost:{port2}")
            );
            assert!(!problem.address.to_string().contains("secret-token"));
        }
        other => panic!("expected Problem(ClientRefused), got {other:?}"),
    }
    serving2.join().unwrap();
}

#[tokio::test]
async fn self_signed_cert_with_hostname_mismatch_preserves_self_signed_and_errors() {
    let (key, certificate) = build_self_signed_certificate("otherhost");
    let (_, other_root) = build_self_signed_certificate("unrelated-ca");

    let (port, serving) = serve_tls_once(&key, &certificate, |tls| {
        reply_and_close(tls, b"strict-fail");
    });
    let address = build_tls_address(port);
    let strict_host = HttpHost::new("updater-test", build_trust_roots(&other_root)).unwrap();
    let failure = strict_host
        .get_detailed(HostRequest::file(&address))
        .await
        .err()
        .unwrap();
    serving.join().unwrap();

    let DetailedRequestFailure::UntrustedCertificate { certificate, .. } = failure else {
        panic!("expected UntrustedCertificate, got {failure:?}");
    };
    assert!(
        certificate.is_self_signed,
        "self-signed leaf must stay is_self_signed=true even when hostname also mismatches"
    );
    assert!(
        certificate
            .verify_error
            .to_ascii_lowercase()
            .contains("self"),
        "verify_error should keep self-signed error, got: {}",
        certificate.verify_error
    );
}

#[derive(Clone, Copy)]
enum LeafSubjectAltName<'a> {
    Dns(&'a str),
    Ip(&'a str),
}

fn build_ca_signed_certificate(leaf_san: LeafSubjectAltName<'_>) -> (X509, PKey<Private>, X509) {
    use openssl::asn1::Asn1Time;
    use openssl::bn::BigNum;
    use openssl::ec::{EcGroup, EcKey};
    use openssl::hash::MessageDigest;
    use openssl::nid::Nid;
    use openssl::x509::X509NameBuilder;
    use openssl::x509::extension::{BasicConstraints, SubjectAlternativeName};

    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    let ca_key = PKey::from_ec_key(EcKey::generate(&group).unwrap()).unwrap();
    let mut ca_name = X509NameBuilder::new().unwrap();
    ca_name
        .append_entry_by_nid(Nid::COMMONNAME, "Private Test CA")
        .unwrap();
    let ca_name = ca_name.build();
    let mut ca_builder = X509::builder().unwrap();
    ca_builder.set_version(2).unwrap();
    let ca_serial = BigNum::from_u32(1).unwrap().to_asn1_integer().unwrap();
    ca_builder.set_serial_number(&ca_serial).unwrap();
    ca_builder.set_subject_name(&ca_name).unwrap();
    ca_builder.set_issuer_name(&ca_name).unwrap();
    ca_builder.set_pubkey(&ca_key).unwrap();
    ca_builder
        .set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    ca_builder
        .set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    let bc = BasicConstraints::new().critical().ca().build().unwrap();
    ca_builder.append_extension(bc).unwrap();
    ca_builder.sign(&ca_key, MessageDigest::sha256()).unwrap();
    let ca_cert = ca_builder.build();

    let common_name = match leaf_san {
        LeafSubjectAltName::Dns(name) | LeafSubjectAltName::Ip(name) => name,
    };
    let leaf_key = PKey::from_ec_key(EcKey::generate(&group).unwrap()).unwrap();
    let mut leaf_name = X509NameBuilder::new().unwrap();
    leaf_name
        .append_entry_by_nid(Nid::COMMONNAME, common_name)
        .unwrap();
    let leaf_name = leaf_name.build();
    let mut leaf_builder = X509::builder().unwrap();
    leaf_builder.set_version(2).unwrap();
    let leaf_serial = BigNum::from_u32(2).unwrap().to_asn1_integer().unwrap();
    leaf_builder.set_serial_number(&leaf_serial).unwrap();
    leaf_builder.set_subject_name(&leaf_name).unwrap();
    leaf_builder.set_issuer_name(&ca_name).unwrap();
    leaf_builder.set_pubkey(&leaf_key).unwrap();
    leaf_builder
        .set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    leaf_builder
        .set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    let san = match leaf_san {
        LeafSubjectAltName::Dns(dns) => SubjectAlternativeName::new()
            .dns(dns)
            .build(&leaf_builder.x509v3_context(Some(&ca_cert), None)),
        LeafSubjectAltName::Ip(ip) => SubjectAlternativeName::new()
            .ip(ip)
            .build(&leaf_builder.x509v3_context(Some(&ca_cert), None)),
    }
    .unwrap();
    leaf_builder.append_extension(san).unwrap();
    leaf_builder.sign(&ca_key, MessageDigest::sha256()).unwrap();
    let leaf_cert = leaf_builder.build();

    (ca_cert, leaf_key, leaf_cert)
}

#[tokio::test]
async fn private_ca_signed_leaf_is_not_reported_as_self_signed() {
    let (ca_cert, leaf_key, leaf_cert) =
        build_ca_signed_certificate(LeafSubjectAltName::Dns("localhost"));

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut acceptor = SslAcceptor::mozilla_intermediate(SslMethod::tls()).unwrap();
    acceptor.set_private_key(&leaf_key).unwrap();
    acceptor.set_certificate(&leaf_cert).unwrap();
    acceptor.add_extra_chain_cert(ca_cert).unwrap();
    let acceptor = acceptor.build();
    let serving = std::thread::spawn(move || {
        let (tcp, _peer) = listener.accept().unwrap();
        if let Ok(mut tls) = acceptor.accept(tcp) {
            reply_and_close(&mut tls, b"private-ca");
        }
    });

    let (_, other_root) = build_self_signed_certificate("unrelated-ca");
    let strict_host = HttpHost::new("updater-test", build_trust_roots(&other_root)).unwrap();
    let failure = strict_host
        .get_detailed(HostRequest::file(&build_tls_address(port)))
        .await
        .err()
        .unwrap();
    serving.join().unwrap();

    let DetailedRequestFailure::UntrustedCertificate { certificate, .. } = failure else {
        panic!("expected UntrustedCertificate, got {failure:?}");
    };
    assert!(
        !certificate.is_self_signed,
        "a leaf signed by an untrusted private CA must not be marked is_self_signed"
    );
    assert_eq!(certificate.der, leaf_cert.to_der().unwrap());
    assert!(certificate.subject.contains("CN=localhost"));
    assert!(certificate.issuer.contains("CN=Private Test CA"));
}

#[tokio::test]
async fn ip_literal_self_signed_cert_succeeds_after_pinning() {
    let (key, certificate) = build_self_signed_certificate("otherhost");
    let (_, other_root) = build_self_signed_certificate("unrelated-ca");
    let expected_der = certificate.to_der().unwrap();
    let expected_sha256 = sha256::Sha256Digest::of(&expected_der);

    let (port, serving) = serve_tls_once(&key, &certificate, |tls| {
        reply_and_close(tls, b"strict-fail");
    });
    let address = Url::parse(&format!("https://127.0.0.1:{port}/file")).unwrap();
    let strict_host = HttpHost::new("updater-test", build_trust_roots(&other_root)).unwrap();
    let failure = strict_host
        .get_detailed(HostRequest::file(&address))
        .await
        .err()
        .unwrap();
    serving.join().unwrap();

    let captured = match failure {
        DetailedRequestFailure::UntrustedCertificate {
            host,
            port: cert_port,
            certificate,
        } => {
            assert_eq!(host, "127.0.0.1");
            assert_eq!(cert_port, port);
            certificate
        }
        DetailedRequestFailure::Request(other) => {
            panic!("expected UntrustedCertificate, got {other:?}");
        }
    };
    assert!(captured.is_self_signed);
    assert_eq!(captured.der, expected_der);
    assert_eq!(captured.sha256, expected_sha256);

    let (retry_port, retry_serving) = serve_tls_once(&key, &certificate, |tls| {
        reply_and_close(tls, b"pinned-ip-ok");
    });
    let retry_address = Url::parse(&format!("https://127.0.0.1:{retry_port}/file")).unwrap();
    let pinned = PinnedCertificate::for_url(&retry_address, captured.der).unwrap();
    let pinned_host = strict_host.with_pinned(pinned).unwrap();
    let response = pinned_host
        .get_detailed(HostRequest::file(&retry_address))
        .await
        .unwrap();
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(read_body_bytes(response).await, b"pinned-ip-ok");
    retry_serving.join().unwrap();
}

#[tokio::test]
async fn ca_trusted_cert_for_other_hostname_is_rejected_as_untrusted() {
    let (ca_cert, leaf_key, leaf_cert) =
        build_ca_signed_certificate(LeafSubjectAltName::Dns("otherhost"));
    let (port, serving) = serve_tls_once(&leaf_key, &leaf_cert, |tls| {
        reply_and_close(tls, b"wrong-host");
    });
    let address = build_tls_address(port);
    let host = HttpHost::new("updater-test", build_trust_roots(&ca_cert)).unwrap();
    let failure = host
        .get_detailed(HostRequest::file(&address))
        .await
        .err()
        .unwrap();
    serving.join().unwrap();

    let DetailedRequestFailure::UntrustedCertificate {
        host: failed_host,
        port: failed_port,
        certificate,
    } = failure
    else {
        panic!("expected UntrustedCertificate, got {failure:?}");
    };
    assert_eq!(failed_host, "localhost");
    assert_eq!(failed_port, port);
    assert!(!certificate.is_self_signed);
    assert_eq!(certificate.der, leaf_cert.to_der().unwrap());
    assert!(
        certificate
            .verify_error
            .to_ascii_lowercase()
            .contains("hostname"),
        "expected hostname mismatch verify_error, got: {}",
        certificate.verify_error
    );
}

#[tokio::test]
async fn ca_trusted_cert_for_matching_ip_succeeds() {
    let (ca_cert, leaf_key, leaf_cert) =
        build_ca_signed_certificate(LeafSubjectAltName::Ip("127.0.0.1"));
    let (port, serving) = serve_tls_once(&leaf_key, &leaf_cert, |tls| {
        reply_and_close(tls, b"ip-ok");
    });
    let address = Url::parse(&format!("https://127.0.0.1:{port}/file")).unwrap();
    let host = HttpHost::new("updater-test", build_trust_roots(&ca_cert)).unwrap();
    let response = host
        .get_detailed(HostRequest::file(&address))
        .await
        .unwrap();
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(read_body_bytes(response).await, b"ip-ok");
    serving.join().unwrap();
}

#[tokio::test]
async fn ca_trusted_cert_for_other_ip_is_rejected_as_untrusted() {
    let (ca_cert, leaf_key, leaf_cert) =
        build_ca_signed_certificate(LeafSubjectAltName::Ip("127.0.0.2"));
    let (port, serving) = serve_tls_once(&leaf_key, &leaf_cert, |tls| {
        reply_and_close(tls, b"wrong-ip");
    });
    let address = Url::parse(&format!("https://127.0.0.1:{port}/file")).unwrap();
    let host = HttpHost::new("updater-test", build_trust_roots(&ca_cert)).unwrap();
    let failure = host
        .get_detailed(HostRequest::file(&address))
        .await
        .err()
        .unwrap();
    serving.join().unwrap();

    let DetailedRequestFailure::UntrustedCertificate {
        host: failed_host,
        port: failed_port,
        certificate,
    } = failure
    else {
        panic!("expected UntrustedCertificate, got {failure:?}");
    };
    assert_eq!(failed_host, "127.0.0.1");
    assert_eq!(failed_port, port);
    assert!(!certificate.is_self_signed);
    assert_eq!(certificate.der, leaf_cert.to_der().unwrap());
    assert!(
        certificate.verify_error.to_ascii_lowercase().contains("ip"),
        "expected IP mismatch verify_error, got: {}",
        certificate.verify_error
    );
}

#[tokio::test]
async fn pinned_cert_does_not_apply_to_redirect_on_different_origin() {
    let (origin_key, origin_cert) = build_self_signed_certificate("localhost");
    let (_, other_root) = build_self_signed_certificate("unrelated-ca");

    // Second server uses the exact same self-signed cert, but on a different port (different origin).
    let (other_port, other_serving) = serve_tls_once(&origin_key, &origin_cert, |tls| {
        reply_and_close(tls, b"should-not-trust");
    });
    let redirect_location = format!("https://localhost:{other_port}/target");
    let (origin_port, origin_serving) = serve_tls_once(&origin_key, &origin_cert, move |tls| {
        read_request(tls);
        write!(
            tls,
            "HTTP/1.1 302 Found\r\nlocation: {redirect_location}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        )
        .unwrap();
        let _closed = tls.shutdown();
    });

    let origin_url = build_tls_address(origin_port);
    let pinned = PinnedCertificate::for_url(&origin_url, origin_cert.to_der().unwrap()).unwrap();
    let host = HttpHost::new("updater-test", build_trust_roots(&other_root))
        .unwrap()
        .with_pinned(pinned)
        .unwrap();

    let result = host.get_detailed(HostRequest::file(&origin_url)).await;
    assert!(matches!(
        result,
        Err(DetailedRequestFailure::UntrustedCertificate { port, .. }) if port == other_port
    ));
    origin_serving.join().unwrap();
    other_serving.join().unwrap();
}
