// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;

use http::header::{AUTHORIZATION, RANGE};
use http::{Method, Request, Response, StatusCode};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

use super::response::{ResponseBody, build_empty_response, build_payload_response};
use super::{PAYLOAD_PATH, Payloads};
use crate::PayloadBody;

pub(super) async fn serve_connection<B: PayloadBody>(
    stream: TcpStream,
    peer: SocketAddr,
    payloads: Arc<Payloads<B>>,
) {
    let service = service_fn(move |request| {
        std::future::ready(Ok::<_, Infallible>(answer(&request, &payloads)))
    });
    let served = http1::Builder::new()
        .serve_connection(TokioIo::new(stream), service)
        .await;
    if let Err(failure) = served
        && !failure.is_incomplete_message()
    {
        log::warn!("the connection from {peer} to the payload server failed: {failure:?}");
    }
}

fn answer<B: PayloadBody>(
    request: &Request<Incoming>,
    payloads: &Payloads<B>,
) -> Response<ResponseBody<B>> {
    let headers = request.headers();
    if request.method() != Method::GET || request.uri().path() != PAYLOAD_PATH {
        return build_empty_response(StatusCode::NOT_FOUND);
    }
    let authorization = headers.get(AUTHORIZATION);
    let served = payloads.with(|payloads| {
        payloads
            .iter()
            .find(|payload| payload.token.is_sent_in(authorization))
            .map(|payload| payload.serving.body())
    });
    let body = match served {
        None => return build_empty_response(StatusCode::NOT_FOUND),
        Some(Err(refusal)) => return build_empty_response(refusal),
        Some(Ok(body)) => body,
    };
    build_payload_response(&body, headers.get(RANGE))
}
