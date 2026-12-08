// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! updaterd finds the releases to which this phone may update and sends the payload of one to
//! `update_engine` over HTTP on the loopback address. servicemanager starts it when a client
//! requests its service, and it ends once every client has stopped using the service and every
//! payload is closed. It registers its service before it reads the running build, so that a
//! fault of that setup reaches the client as the answer to its request.

#![forbid(unsafe_code)]

mod build_properties;
mod interface;
mod running_slot;
mod service;
#[cfg(debuggable)]
mod shell;
mod updater;

use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use binder::{BinderFeatures, ProcessState};
use custom_updater::aidl::custom::updater::IUpdater::{BnUpdater, BpUpdater, IUpdater};
use log::LevelFilter;
use open_payload::join_causes;

use crate::service::UpdaterService;
use crate::updater::LazySetup;

/// The folder of updaterd on the data partition, made by its init script.
const DATA_FOLDER: &str = "/data/misc/updaterd";

fn main() -> ExitCode {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("updaterd")
            .with_max_level(LevelFilter::Info),
    );
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            log::error!("updaterd cannot start: {}", join_causes(&failure));
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), StartFailure> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(StartFailure::Runtime)?;
    let setup = LazySetup::new(PathBuf::from(DATA_FOLDER));
    let service = UpdaterService::new(runtime.handle().clone(), setup);
    let binder = BnUpdater::new_binder(service, BinderFeatures::default());
    binder::register_lazy_service(
        <BpUpdater as IUpdater>::get_descriptor(),
        binder.as_binder(),
    )
    .map_err(StartFailure::Register)?;
    ProcessState::start_thread_pool();
    ProcessState::join_thread_pool();
    Ok(())
}

#[derive(Debug)]
enum StartFailure {
    Runtime(io::Error),
    Register(binder::StatusCode),
}

impl fmt::Display for StartFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Runtime(_) => f.write_str("the runtime for network tasks cannot be built"),
            Self::Register(status) => write!(f, "the service cannot be registered: {status:?}"),
        }
    }
}

impl Error for StartFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Runtime(source) => Some(source),
            Self::Register(_) => None,
        }
    }
}
