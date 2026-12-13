// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::future;
use std::sync::Arc;

use futures::FutureExt;
use futures::future::BoxFuture;
use transfer_retry::TransferFailure;
use update_core::StockHost;
use url::Url;

use crate::address::RedactedAddress;
use crate::{Host, HostRequest, HostResponse, RequestFailure};

/// Checks that the host of `address` is present in `allowed`, returning
/// [`RequestFailure::HostNotAllowed`] before any DNS lookup or connection when absent.
pub(crate) fn check_host_allowed(
    address: &Url,
    allowed: &BTreeSet<StockHost>,
) -> Result<(), RequestFailure> {
    let Some(host) = address.host_str().and_then(StockHost::parse) else {
        log::warn!(
            "refusing request to address without a valid host {}",
            RedactedAddress::of(address)
        );
        return Err(RequestFailure::Transfer(TransferFailure::ClientRefused));
    };
    if !allowed.contains(&host) {
        log::warn!(
            "refusing request to unconsented host {}",
            RedactedAddress::of(address)
        );
        return Err(RequestFailure::HostNotAllowed(host));
    }
    Ok(())
}

/// A [`Host`] that forwards requests only to hosts present in an allowlist, refusing any other
/// host with [`RequestFailure::HostNotAllowed`] before contacting it.
///
/// The allowlist is checked on the initial request host and propagated via
/// [`HostRequest::allowed_hosts`] so the underlying [`crate::HttpHost`] also refuses redirects to
/// any unconsented host before performing DNS lookup or connecting.
pub struct AllowedHosts {
    inner: Arc<dyn Host>,
    allowed: BTreeSet<StockHost>,
}

impl AllowedHosts {
    /// Wraps `inner` so requests, including any redirects followed by `inner`, are forwarded
    /// only when the target host is in `allowed`.
    #[must_use]
    pub fn new(inner: Arc<dyn Host>, allowed: BTreeSet<StockHost>) -> Self {
        Self { inner, allowed }
    }
}

impl Host for AllowedHosts {
    fn get<'a>(
        &'a self,
        mut request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>> {
        if let Err(failure) = check_host_allowed(request.address, &self.allowed) {
            return future::ready(Err(failure)).boxed();
        }
        request.allowed_hosts = Some(&self.allowed);
        self.inner.get(request)
    }
}

#[cfg(test)]
mod tests {
    use http::StatusCode;

    use super::*;
    use crate::testing::{HostedFile, MemoryHost};

    #[tokio::test]
    async fn allowed_hosts_refuses_unconsented_host_without_contacting_inner_host() {
        let address = Url::parse("https://firmware.example/ota.zip").unwrap();
        let inner = MemoryHost::with([(address.as_str(), HostedFile::of(b"data"))]);
        let gated = AllowedHosts::new(inner.clone(), BTreeSet::new());

        let result = gated.get(HostRequest::file(&address)).await;

        assert_eq!(
            result.err(),
            Some(RequestFailure::HostNotAllowed(
                StockHost::parse("firmware.example").unwrap()
            ))
        );
        assert_eq!(inner.requests(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn allowed_hosts_forwards_consented_host_case_insensitively() {
        let address = Url::parse("https://Firmware.Example/ota.zip").unwrap();
        let inner = MemoryHost::with([(address.as_str(), HostedFile::of(b"data"))]);
        let gated = AllowedHosts::new(inner.clone(), StockHost::parse_set(["  FIRMWARE.EXAMPLE "]));

        let response = gated.get(HostRequest::file(&address)).await.unwrap();

        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(inner.requests().len(), 1);
    }

    #[tokio::test]
    async fn allowed_hosts_reports_host_not_allowed_for_trailing_dot_and_underscore_hosts() {
        for (url, expected) in [
            ("https://cdn.example./ota.zip", "cdn.example"),
            ("https://_cdn.example.com/ota.zip", "_cdn.example.com"),
        ] {
            let address = Url::parse(url).unwrap();
            let inner = MemoryHost::with([(address.as_str(), HostedFile::of(b"data"))]);
            let gated = AllowedHosts::new(inner.clone(), BTreeSet::new());

            let result = gated.get(HostRequest::file(&address)).await;

            assert_eq!(
                result.err(),
                Some(RequestFailure::HostNotAllowed(
                    StockHost::parse(expected).unwrap()
                ))
            );
            assert_eq!(inner.requests(), Vec::<String>::new());
        }
    }
}
