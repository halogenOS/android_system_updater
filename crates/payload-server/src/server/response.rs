// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::ops::Range;
use std::sync::Arc;

use byte_range::{ACCEPTED_RANGES, RequestedRange, build_unsatisfied_range_field};
use bytes::Bytes;
use futures::stream;
use http::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE};
use http::{HeaderName, HeaderValue, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Empty, StreamBody};
use tokio::sync::mpsc;

use crate::PayloadBody;
use crate::body::ResponseOut;

pub(super) type ResponseBody<B> = BoxBody<Bytes, <B as PayloadBody>::Stop>;

pub(super) fn build_payload_response<B: PayloadBody>(
    body: &Arc<B>,
    range_field: Option<&HeaderValue>,
) -> Response<ResponseBody<B>> {
    let size = body.size();
    match RequestedRange::of(range_field, size) {
        RequestedRange::Whole => with_header(
            build_range_response(body, 0..size),
            ACCEPT_RANGES,
            ACCEPTED_RANGES,
        ),
        RequestedRange::Part(span) => {
            let mut response = build_range_response(body, span.range());
            *response.status_mut() = StatusCode::PARTIAL_CONTENT;
            with_header(
                response,
                CONTENT_RANGE,
                span.build_content_range_field(size),
            )
        }
        RequestedRange::Unsatisfiable => with_header(
            build_empty_response(StatusCode::RANGE_NOT_SATISFIABLE),
            CONTENT_RANGE,
            build_unsatisfied_range_field(size),
        ),
    }
}

fn with_header<T>(mut response: Response<T>, name: HeaderName, value: HeaderValue) -> Response<T> {
    let _no_earlier_value = response.headers_mut().insert(name, value);
    response
}

pub(super) fn build_empty_response<E>(status: StatusCode) -> Response<BoxBody<Bytes, E>> {
    let mut response = Response::new(Empty::new().map_err(|never| match never {}).boxed());
    *response.status_mut() = status;
    response
}

fn build_range_response<B: PayloadBody>(
    body: &Arc<B>,
    range: Range<u64>,
) -> Response<ResponseBody<B>> {
    let length = range.end - range.start;
    let (frames, mut received) = mpsc::channel(1);
    let body = Arc::clone(body);
    drop(tokio::task::spawn_blocking(move || {
        let mut out = ResponseOut { frames };
        if let Err(stop) = body.write_range(range, &mut out) {
            let _client_gone_too = out.frames.blocking_send(Err(stop));
        }
    }));
    with_header(
        Response::new(
            StreamBody::new(stream::poll_fn(move |context| received.poll_recv(context))).boxed(),
        ),
        CONTENT_LENGTH,
        HeaderValue::from(length),
    )
}
