// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;
use std::ops::Range;

use bytes::Bytes;
use http::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use http::{HeaderValue, Request};
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1 as client;
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

use super::*;
use crate::{ClientLeft, ResponseOut};

const CHUNK: usize = 7;

struct MemoryBody(Vec<u8>);

impl MemoryBody {
    fn new() -> Arc<Self> {
        Arc::new(Self((0..100).collect()))
    }
}

#[derive(Debug)]
struct BodyStopped;

impl fmt::Display for BodyStopped {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the payload stopped")
    }
}

impl std::error::Error for BodyStopped {}

impl PayloadBody for MemoryBody {
    type Stop = BodyStopped;

    fn size(&self) -> u64 {
        u64::try_from(self.0.len()).unwrap()
    }

    fn write_range(
        &self,
        range: Range<u64>,
        out: &mut ResponseOut<BodyStopped>,
    ) -> Result<(), BodyStopped> {
        let range = usize::try_from(range.start).unwrap()..usize::try_from(range.end).unwrap();
        for chunk in self.0[range].chunks(CHUNK) {
            out.send(chunk.to_vec()).map_err(|ClientLeft| BodyStopped)?;
        }
        Ok(())
    }
}

struct StoppingBody;

impl PayloadBody for StoppingBody {
    type Stop = BodyStopped;

    fn size(&self) -> u64 {
        100
    }

    fn write_range(
        &self,
        _range: Range<u64>,
        out: &mut ResponseOut<BodyStopped>,
    ) -> Result<(), BodyStopped> {
        out.send(vec![0; CHUNK]).map_err(|ClientLeft| BodyStopped)?;
        Err(BodyStopped)
    }
}

struct Answer {
    status: StatusCode,
    content_range: Option<String>,
    content_length: Option<u64>,
    bytes: Result<Vec<u8>, hyper::Error>,
}

async fn send_request<B: PayloadBody>(
    server: &PayloadServer<B>,
    request: http::request::Builder,
) -> Answer {
    let uri = server.payload_uri();
    let stream = TcpStream::connect(uri.authority().unwrap().as_str())
        .await
        .unwrap();
    let (mut sender, connection) = client::handshake(TokioIo::new(stream)).await.unwrap();
    let connection = tokio::spawn(connection);
    let request = request
        .header(http::header::HOST, uri.authority().unwrap().as_str())
        .body(Full::new(Bytes::new()))
        .unwrap();
    let response = sender.send_request(request).await.unwrap();
    let header = |name| {
        response
            .headers()
            .get(name)
            .map(|value: &HeaderValue| value.to_str().unwrap().to_owned())
    };
    let content_range = header(CONTENT_RANGE);
    let content_length = header(CONTENT_LENGTH).map(|length| length.parse().unwrap());
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .map(|collected| collected.to_bytes().to_vec());
    connection.abort();
    Answer {
        status,
        content_range,
        content_length,
        bytes,
    }
}

fn build_get_request(authorization: &str) -> http::request::Builder {
    Request::get(PAYLOAD_PATH).header(AUTHORIZATION, authorization)
}

fn serve<B: PayloadBody>(server: &PayloadServer<B>, body: Arc<B>) -> (ServedPayload<B>, String) {
    let token = Token::draw().unwrap();
    let authorization = token.authorization().to_owned();
    (server.serve(body, token), authorization)
}

async fn start<B: PayloadBody>(body: Arc<B>) -> (PayloadServer<B>, ServedPayload<B>, String) {
    let server = PayloadServer::start().await.unwrap();
    let (payload, token) = serve(&server, body);
    (server, payload, token)
}

#[tokio::test]
async fn listens_on_the_loopback_address() {
    let (server, _payload, _token) = start(MemoryBody::new()).await;
    assert_eq!(
        server.payload_uri().host(),
        Some(Ipv4Addr::LOCALHOST.to_string().as_str())
    );
}

#[tokio::test]
async fn a_request_without_range_gets_the_whole_payload() {
    let (server, _payload, token) = start(MemoryBody::new()).await;
    let answer = send_request(&server, build_get_request(&token)).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.content_length, Some(100));
    assert_eq!(answer.bytes.unwrap(), MemoryBody::new().0);
}

#[tokio::test]
async fn a_range_gets_its_bytes() {
    let (server, _payload, token) = start(MemoryBody::new()).await;
    let answer = send_request(
        &server,
        build_get_request(&token).header(RANGE, "bytes=10-29"),
    )
    .await;
    assert_eq!(answer.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(answer.content_range.as_deref(), Some("bytes 10-29/100"));
    assert_eq!(answer.content_length, Some(20));
    assert_eq!(answer.bytes.unwrap(), (10..30).collect::<Vec<u8>>());
}

#[tokio::test]
async fn a_range_past_the_end_ends_at_the_end() {
    let (server, _payload, token) = start(MemoryBody::new()).await;
    let answer = send_request(
        &server,
        build_get_request(&token).header(RANGE, "bytes=95-1000"),
    )
    .await;
    assert_eq!(answer.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(answer.content_range.as_deref(), Some("bytes 95-99/100"));
    assert_eq!(answer.bytes.unwrap(), (95..100).collect::<Vec<u8>>());
}

#[tokio::test]
async fn a_range_after_the_end_is_not_satisfiable() {
    let (server, _payload, token) = start(MemoryBody::new()).await;
    let answer = send_request(
        &server,
        build_get_request(&token).header(RANGE, "bytes=100-"),
    )
    .await;
    assert_eq!(answer.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(answer.content_range.as_deref(), Some("bytes */100"));
}

#[tokio::test]
async fn every_range_but_one_range_from_a_position_is_not_satisfiable() {
    let (server, _payload, token) = start(MemoryBody::new()).await;
    for range in ["bytes=-10", "bytes=0-1,5-6", "bytes=20-10"] {
        let answer = send_request(&server, build_get_request(&token).header(RANGE, range)).await;
        assert_eq!(answer.status, StatusCode::RANGE_NOT_SATISFIABLE, "{range}");
    }
}

#[tokio::test]
async fn a_new_payload_closes_the_one_before() {
    let (server, payload, token) = start(MemoryBody::new()).await;
    let (next, next_token) = serve(&server, MemoryBody::new());

    assert_eq!(
        send_request(&server, build_get_request(&token))
            .await
            .status,
        StatusCode::GONE
    );
    assert_eq!(
        send_request(&server, build_get_request(&next_token))
            .await
            .status,
        StatusCode::OK
    );
    drop((payload, next));
}

#[tokio::test]
async fn requests_without_the_token_or_path_are_not_found() {
    let (server, _payload, token) = start(MemoryBody::new()).await;
    let other = Token::draw().unwrap().authorization().to_owned();
    for builder in [
        Request::get(PAYLOAD_PATH),
        build_get_request(&other),
        Request::post(PAYLOAD_PATH).header(AUTHORIZATION, &token),
        Request::get("/other").header(AUTHORIZATION, &token),
    ] {
        assert_eq!(
            send_request(&server, builder).await.status,
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn a_failed_payload_answers_internal_server_error() {
    let (server, payload, token) = start(MemoryBody::new()).await;
    payload.fail();
    let answer = send_request(&server, build_get_request(&token)).await;
    assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn a_closed_payload_answers_gone() {
    let (server, payload, token) = start(MemoryBody::new()).await;
    payload.close();
    let answer = send_request(&server, build_get_request(&token)).await;
    assert_eq!(answer.status, StatusCode::GONE);
}

#[tokio::test]
async fn a_payload_that_stops_breaks_off_its_response() {
    let (server, _payload, token) = start(Arc::new(StoppingBody)).await;
    let answer = send_request(&server, build_get_request(&token)).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert!(answer.bytes.is_err());
}

struct EndlessBody(std::sync::mpsc::SyncSender<ClientLeft>);

impl PayloadBody for EndlessBody {
    type Stop = BodyStopped;

    fn size(&self) -> u64 {
        1 << 40
    }

    fn write_range(
        &self,
        _range: Range<u64>,
        out: &mut ResponseOut<BodyStopped>,
    ) -> Result<(), BodyStopped> {
        loop {
            if let Err(left) = out.send(vec![0; CHUNK]) {
                self.0.send(left).unwrap();
                return Err(BodyStopped);
            }
        }
    }
}

#[tokio::test]
async fn a_payload_that_sends_stops_once_its_client_leaves() {
    let (noticed, left) = std::sync::mpsc::sync_channel(1);
    assert_eq!(
        leave_early(Arc::new(EndlessBody(noticed)), left).await,
        ClientLeft
    );
}

struct WaitingBody(std::sync::mpsc::SyncSender<ClientLeft>);

impl PayloadBody for WaitingBody {
    type Stop = BodyStopped;

    fn size(&self) -> u64 {
        100
    }

    fn write_range(
        &self,
        _range: Range<u64>,
        out: &mut ResponseOut<BodyStopped>,
    ) -> Result<(), BodyStopped> {
        self.0
            .send(futures::executor::block_on(out.wait_until_left()))
            .unwrap();
        Err(BodyStopped)
    }
}

#[tokio::test]
async fn a_payload_that_waits_learns_that_its_client_left() {
    let (noticed, left) = std::sync::mpsc::sync_channel(1);
    assert_eq!(
        leave_early(Arc::new(WaitingBody(noticed)), left).await,
        ClientLeft
    );
}

async fn leave_early<B: PayloadBody>(
    body: Arc<B>,
    left: std::sync::mpsc::Receiver<ClientLeft>,
) -> ClientLeft {
    let (server, _payload, token) = start(body).await;
    let uri = server.payload_uri();
    let stream = TcpStream::connect(uri.authority().unwrap().as_str())
        .await
        .unwrap();
    let (mut sender, connection) = client::handshake(TokioIo::new(stream)).await.unwrap();
    let connection = tokio::spawn(connection);
    let response = sender
        .send_request(
            build_get_request(&token)
                .body(Full::new(Bytes::new()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    drop(response);
    connection.abort();
    tokio::task::spawn_blocking(move || left.recv().unwrap())
        .await
        .unwrap()
}

#[test]
fn a_token_is_never_printed() {
    let token = Token::draw().unwrap();
    assert!(!format!("{token:?}").contains(token.authorization()));
}
