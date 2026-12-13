// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io;

use http::header::RETRY_AFTER;
use http::{HeaderMap, HeaderValue, StatusCode};
use url::Url;

use super::*;

#[test]
fn a_pause_that_cannot_be_drawn_is_a_fault_of_serving_on_the_phone() {
    let failure = SessionFailure::Piece {
        piece: Piece {
            sha256: Sha256Digest::of(b"boot"),
            size: 4,
        },
        failure: PieceFailure::PauseNotDrawn {
            after: HostProblem::new(
                &Url::parse("https://example.org/boot.img").unwrap(),
                TransferFailure::Connection,
            ),
            source: io::ErrorKind::Unsupported.into(),
        },
    };

    assert!(matches!(
        Problem::of_session(&failure, SystemTime::UNIX_EPOCH),
        Problem::LocalFault(LocalFault::ServingFails)
    ));
}

#[test]
fn the_user_information_and_query_of_an_address_reach_neither_texts_nor_host_faults() {
    let address =
        Url::parse("https://updater-user:secret@files.example/boot.img?signature=secret#secret")
            .unwrap();
    let problem = HostProblem::new(&address, TransferFailure::Connection);
    let difference = HostDifference::new(&address, HostDifferenceKind::OtherBytes);
    let (Problem::Unreachable(problem_fault), Problem::HostDiffers(difference_fault)) = (
        Problem::of_retried(&problem, SystemTime::UNIX_EPOCH),
        Problem::of_difference(&difference),
    ) else {
        panic!("a host problem and a host difference do not become host faults");
    };

    for text in [
        format!("{problem:?}"),
        problem.to_string(),
        format!("{difference:?}"),
        difference.to_string(),
        format!("{problem_fault:?}"),
        problem_fault.address.to_string(),
        format!("{difference_fault:?}"),
        difference_fault.address.to_string(),
    ] {
        assert!(!text.contains("updater-user"), "{text}");
        assert!(!text.contains("secret"), "{text}");
    }
}

#[test]
fn a_host_answer_carries_the_status_and_the_wait_asked_for_by_the_host() {
    let address = Url::parse("https://example.org/boot.img").unwrap();
    let now = SystemTime::UNIX_EPOCH + Duration::from_hours(1);
    let retry_two_minutes_later = HeaderMap::from_iter([(
        RETRY_AFTER,
        HeaderValue::from_static("Thu, 01 Jan 1970 01:02:00 GMT"),
    )]);
    let cases = [
        (
            TransferFailure::of_response(StatusCode::SERVICE_UNAVAILABLE, &retry_two_minutes_later),
            HostAnswer::RetryLater {
                status: StatusCode::SERVICE_UNAVAILABLE.as_u16(),
                wait: Duration::from_mins(2),
            },
        ),
        (
            TransferFailure::of_response(StatusCode::NOT_FOUND, &HeaderMap::new()),
            HostAnswer::Status(StatusCode::NOT_FOUND.as_u16()),
        ),
        (
            TransferFailure::of_response(StatusCode::TOO_MANY_REQUESTS, &HeaderMap::new()),
            HostAnswer::RateLimited {
                status: StatusCode::TOO_MANY_REQUESTS.as_u16(),
                wait: None,
            },
        ),
        (
            TransferFailure::of_response(StatusCode::FORBIDDEN, &retry_two_minutes_later),
            HostAnswer::RateLimited {
                status: StatusCode::FORBIDDEN.as_u16(),
                wait: Some(Duration::from_mins(2)),
            },
        ),
        (
            TransferFailure::of_github_api_response(StatusCode::FORBIDDEN, &HeaderMap::new()),
            HostAnswer::RateLimited {
                status: StatusCode::FORBIDDEN.as_u16(),
                wait: None,
            },
        ),
        (
            TransferFailure::of_response(StatusCode::FORBIDDEN, &HeaderMap::new()),
            HostAnswer::Status(StatusCode::FORBIDDEN.as_u16()),
        ),
        (TransferFailure::Connection, HostAnswer::NoConnection),
        (TransferFailure::ClientRefused, HostAnswer::ClientRefused),
        (
            TransferFailure::CrossOriginRefused,
            HostAnswer::ClientRefused,
        ),
    ];

    for (failure, expected) in cases {
        let Problem::Unreachable(fault) =
            Problem::of_retried(&HostProblem::new(&address, failure), now)
        else {
            panic!("a retried host problem does not make the host unreachable");
        };
        assert_eq!(fault.answer, expected);
    }
}

#[test]
fn a_piece_unreadable_on_the_phone_is_a_local_copy_that_cannot_be_read() {
    let failure = SessionFailure::Piece {
        piece: Piece {
            sha256: Sha256Digest::of(b"vendor"),
            size: 6,
        },
        failure: PieceFailure::Unreadable(io::ErrorKind::InvalidData.into()),
    };

    assert!(matches!(
        Problem::of_session(&failure, SystemTime::UNIX_EPOCH),
        Problem::LocalFault(LocalFault::LocalCopyUnreadable)
    ));
}

#[test]
fn a_piece_refused_for_host_consent_reports_host_consent_required() {
    let host = StockHost::parse("cdn.example.com").unwrap();
    let failure = SessionFailure::Piece {
        piece: Piece {
            sha256: Sha256Digest::of(b"modem"),
            size: 5,
        },
        failure: PieceFailure::HostConsentRequired(host.clone()),
    };

    assert!(matches!(
        Problem::of_session(&failure, SystemTime::UNIX_EPOCH),
        Problem::HostConsentRequired(ref reported) if reported == &host
    ));
}
