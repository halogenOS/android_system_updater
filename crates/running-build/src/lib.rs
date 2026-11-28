// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! Reads what the verdicts need of the running build from its system properties
//! and from the certificates of `otacerts.zip`.

#![forbid(unsafe_code)]

mod build;
mod certificates;
mod partition_times;
#[cfg(test)]
mod testing;

pub use build::{BuildProperties, RunningBuildError, read_running_build};
pub use certificates::CertificatesError;
