// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use open_payload::{
    HttpHost, LocalFault, PayloadSetup, PublishedReleases, RemoteUrlSetup, ServedBody,
    connect_platform_host, join_causes,
};
use payload_server::PayloadServer;
use release::RepositoryName;
use running_build::{BuildProperties, RunningBuildError, read_running_build};
use tokio::sync::OnceCell;
use update_core::{PoisonTolerantMutex, RunningBuild, run_blocking};

use crate::build_properties::SystemProperties;
use crate::running_slot::SlotReader;

/// The GitHub repository, `account/repository`, in which the releases for this build are
/// published.
const RELEASE_REPOSITORY: &str = "ro.updater.release_repository";

/// The certificates against which `update_engine` checks payload signatures
/// (`system/update_engine/aosp/platform_constants_android.cc:29`).
const OTACERTS: &str = "/system/etc/security/otacerts.zip";

/// The folder in which `update_verifier` reads the care map of the new slot
/// (`bootable/recovery/update_verifier/update_verifier.cpp:71`).
const CARE_MAP_FOLDER: &str = "/data/ota_package";

struct CoreSetup {
    running: PoisonTolerantMutex<Option<RunningBuild>>,
    base_host: Arc<HttpHost>,
    server: Arc<PayloadServer<ServedBody>>,
    remote: Arc<RemoteUrlSetup>,
    pieces: PathBuf,
    care_map_folder: PathBuf,
}

/// The work of updaterd, set up by the first request that needs it, so that the service is
/// registered before updaterd reads the running build and opens its server, and a fault of that
/// setup reaches the client as the answer to its request. A setup that fails is not kept: the
/// next request sets it up again, so that a passing fault does not last until updaterd ends.
///
/// Core setup (running device, platform trust roots, loopback payload server) is initialized
/// independently of `ro.updater.release_repository`, so direct URL installs work even when no
/// release repository is configured.
pub(crate) struct LazySetup {
    /// The folder of updaterd on the data partition.
    data: PathBuf,
    core: OnceCell<Arc<CoreSetup>>,
    published: OnceCell<Arc<PayloadSetup<PublishedReleases>>>,
}

impl LazySetup {
    /// The setup of updaterd with its files in the folder `data`, not set up yet.
    pub(crate) fn new(data: PathBuf) -> Self {
        Self {
            data,
            core: OnceCell::new(),
            published: OnceCell::new(),
        }
    }

    async fn read_core(&self) -> Result<&Arc<CoreSetup>, LocalFault> {
        self.core
            .get_or_try_init(|| async { start_core(&self.data).await.map(Arc::new) })
            .await
    }

    /// The remote URL setup, initialized without requiring a configured release repository.
    ///
    /// # Errors
    ///
    /// Fails with the fault of core setup, logged; the next call tries again.
    pub(crate) async fn read_remote(&self) -> Result<&Arc<RemoteUrlSetup>, LocalFault> {
        self.read_core().await.map(|core| &core.remote)
    }

    /// The published release setup, set up now when no request set it up before.
    ///
    /// # Errors
    ///
    /// Fails with the fault of the setup, logged; the next call tries again.
    pub(crate) async fn read(&self) -> Result<&Arc<PayloadSetup<PublishedReleases>>, LocalFault> {
        self.published
            .get_or_try_init(|| async {
                let core = self.read_core().await?;
                start_published(&self.data, core).await.map(Arc::new)
            })
            .await
    }
}

async fn start_core(data: &Path) -> Result<CoreSetup, LocalFault> {
    let running = read_running()?;
    let device = running.device.clone();
    let base_host = run_blocking(connect_platform_host)
        .await
        .map_err(|failure| {
            log::error!(
                "the TLS client for hosts cannot be built: {}",
                join_causes(&failure)
            );
            failure.fault()
        })?;
    let server = Arc::new(PayloadServer::start().await.map_err(|failure| {
        log::error!("the payload server cannot start: {}", join_causes(&failure));
        LocalFault::ServingFails
    })?);
    let care_map_folder = PathBuf::from(CARE_MAP_FOLDER);
    let remote = Arc::new(RemoteUrlSetup::new(
        device,
        Arc::clone(&base_host),
        Arc::clone(&server),
        care_map_folder.clone(),
    ));
    Ok(CoreSetup {
        running: PoisonTolerantMutex::new(Some(running)),
        base_host,
        server,
        remote,
        pieces: data.join("pieces"),
        care_map_folder,
    })
}

async fn start_published(
    data: &Path,
    core: &CoreSetup,
) -> Result<PayloadSetup<PublishedReleases>, LocalFault> {
    let repository = read_release_repository()?;
    let running = match core.running.with(Option::take) {
        Some(running) => running,
        None => read_running()?,
    };
    let pages = data.join("feed");
    let host = Arc::clone(&core.base_host);
    let opener = run_blocking(move || {
        PublishedReleases::connect_with_host(
            host,
            &repository,
            running,
            pages,
            Arc::new(SlotReader::default()),
        )
    })
    .await
    .map_err(|failure| {
        log::error!("the releases cannot be read: {}", join_causes(&failure));
        failure.fault()
    })?;
    Ok(PayloadSetup {
        opener,
        server: Arc::clone(&core.server),
        pieces: core.pieces.clone(),
        care_map_folder: core.care_map_folder.clone(),
    })
}

fn read_release_repository() -> Result<RepositoryName, LocalFault> {
    let text = SystemProperties
        .read_property(RELEASE_REPOSITORY)
        .map_err(|failure| log_unreadable_running_build(&failure))?
        .ok_or_else(|| {
            log::error!("{RELEASE_REPOSITORY} is not set, so updaterd cannot find a release");
            LocalFault::NoReleaseRepository
        })?;
    text.parse().map_err(|invalid| {
        log::error!(
            "{RELEASE_REPOSITORY} does not set a repository: {}",
            join_causes(&invalid)
        );
        LocalFault::NoReleaseRepository
    })
}

fn read_running() -> Result<RunningBuild, LocalFault> {
    let otacerts = fs::read(OTACERTS).map_err(|failure| {
        log::error!("{OTACERTS} cannot be read: {}", join_causes(&failure));
        LocalFault::UpdateKeysUnreadable
    })?;
    read_running_build(SystemProperties, &otacerts).map_err(|failure| match failure {
        RunningBuildError::Certificates(_) => {
            log::error!(
                "the update keys in {OTACERTS} cannot be read: {}",
                join_causes(&failure)
            );
            LocalFault::UpdateKeysUnreadable
        }
        RunningBuildError::PropertyUnreadable { .. }
        | RunningBuildError::PropertyMissing(_)
        | RunningBuildError::DeviceUnreadable(_)
        | RunningBuildError::BuildTimeUnreadable(_)
        | RunningBuildError::PatchLevelUnreadable(_) => log_unreadable_running_build(&failure),
    })
}

fn log_unreadable_running_build(failure: &(dyn Error + 'static)) -> LocalFault {
    log::error!("the running build cannot be read: {}", join_causes(failure));
    LocalFault::RunningBuildUnreadable
}
