// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The life of an open payload, from the request for a release until the caller closes the
//! payload or `update_engine` applies it, and the problems reported by the payload and by a
//! check, in the terms of the updater.

#![forbid(unsafe_code)]

mod care_map_file;
mod check_stage;
mod lifecycle;
mod problem;
mod progress_throttle;
mod published_releases;
mod remote_zip;
mod reports;
mod served_body;
mod session_body;

pub use check_stage::{CheckReport, CheckStage};
pub use lifecycle::{
    EndFailure, OpenPayload, PayloadEnder, PayloadListener, PayloadLocation, PayloadSession,
    PayloadSetup, SessionOpener,
};
pub use problem::{
    HostAnswer, HostFault, InvalidRelease, LocalFault, Problem, convert_to_signed_count,
};
pub use published_releases::{
    PublishedReleases, ReleaseSession, StartFailure, connect_platform_host,
};
pub use release_sources::{HttpHost, RemoteOtaInspection, RemoteOtaInvalid, RemoteOtaPackage};
pub use remote_zip::{RemoteUrlRequest, RemoteUrlSetup};
pub use reports::SessionReporter;
pub use served_body::ServedBody;
pub use session_body::SessionBody;
pub use update_core::{StockHost, join_causes};
