// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinError, JoinSet};

use super::Payloads;
use super::connection::serve_connection;
use crate::PayloadBody;

/// The server stopped accepting connections: the listening socket fails in a way that the next
/// connection does not avoid.
#[derive(Debug)]
pub struct AcceptFailure(io::Error);

impl fmt::Display for AcceptFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the payload server stopped accepting connections")
    }
}

impl Error for AcceptFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.0)
    }
}

/// The failures of `accept` that belong to the one connection taken off the queue, so the next
/// `accept` may succeed. They are the failures in the section "ERRORS" of accept(2) that concern
/// one connection, the timeout that accept(2) lists among the errors of a new socket, and the
/// pending network errors of a new TCP connection, which Linux returns from `accept` and which a
/// server handles like `EAGAIN` (accept(2), sections "ERRORS" and "Error handling",
/// <https://man7.org/linux/man-pages/man2/accept.2.html>, checked 2026-11-29).
const CONNECTION_FAILURES: [i32; 14] = [
    libc::EAGAIN,
    libc::EWOULDBLOCK,
    libc::ECONNABORTED,
    libc::EINTR,
    libc::EPERM,
    libc::EPROTO,
    libc::ETIMEDOUT,
    libc::ENETDOWN,
    libc::ENOPROTOOPT,
    libc::EHOSTDOWN,
    libc::ENONET,
    libc::EHOSTUNREACH,
    libc::EOPNOTSUPP,
    libc::ENETUNREACH,
];

fn fails_one_connection(failure: &io::Error) -> bool {
    failure
        .raw_os_error()
        .is_some_and(|code| CONNECTION_FAILURES.contains(&code))
}

pub(super) async fn accept_connections<B: PayloadBody>(
    listener: TcpListener,
    payloads: Arc<Payloads<B>>,
) -> AcceptFailure {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                if let Err(failure) = start_connection(accepted, &mut connections, &payloads) {
                    return failure;
                }
            }
            Some(served) = connections.join_next() => log_panic(served),
        }
    }
}

fn start_connection<B: PayloadBody>(
    accepted: io::Result<(TcpStream, SocketAddr)>,
    connections: &mut JoinSet<()>,
    payloads: &Arc<Payloads<B>>,
) -> Result<(), AcceptFailure> {
    match accepted {
        Ok((stream, peer)) => {
            let _join_set_owns_the_task =
                connections.spawn(serve_connection(stream, peer, Arc::clone(payloads)));
        }
        Err(failure) if fails_one_connection(&failure) => {
            log::warn!("a connection to the payload server failed as it arrived: {failure}");
        }
        Err(failure) => return Err(AcceptFailure(failure)),
    }
    Ok(())
}

fn log_panic(served: Result<(), JoinError>) {
    if let Err(panicked) = served {
        log::error!("a connection to the payload server ended in a panic: {panicked}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_network_error_of_a_new_connection_leaves_the_server_accepting() {
        assert!(fails_one_connection(&io::Error::from_raw_os_error(
            libc::EPROTO
        )));
        assert!(!fails_one_connection(&io::Error::from_raw_os_error(
            libc::EBADF
        )));
    }
}
