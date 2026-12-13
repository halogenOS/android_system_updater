// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The places from which updaterd fetches releases and the payload pieces of each release: the
//! releases of a GitHub repository, the files published with them, the git repositories and
//! the stock firmware used by a release.

#![forbid(unsafe_code)]

mod address;
mod allowed_hosts;
mod assets;
mod connector;
mod difference;
mod git_blobs;
mod github;
mod host;
mod http_host;
mod remote_ota;
mod stock;
#[cfg(test)]
mod testing;
mod tls;
mod transfer;
mod trust;

pub use address::{AddressError, RedactedAddress};
pub use allowed_hosts::AllowedHosts;
pub use assets::ReleaseAssets;
pub use difference::{Difference, HostDifference, HostDifferenceKind};
pub use git_blobs::GitBlobs;
pub use github::{GithubReleases, ListedPage, PageCache};
pub use host::{DetailedRequestFailure, Host, HostRequest, HostResponse, RequestFailure};
pub use http_host::HttpHost;
pub use remote_ota::{
    RemoteOtaInspection, RemoteOtaInvalid, RemoteOtaPackage, inspect_remote_ota_zip,
    parse_https_url,
};
pub use stock::{MissingRange, StockArchives, StockProblem};
pub use tls::{PinnedCertificate, PinnedCertificateError, UntrustedCertificate};
pub use transfer::{HostProblem, draw_pause_spread};
pub use trust::{TlsSetupFailure, TrustRoots, TrustRootsFailure};
