// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use release::{Release, ReleaseTag, RepositoryName};
use release_sources::{
    AddressError, AllowedHosts, Difference, GitBlobs, GithubReleases, Host, HostDifference,
    HostProblem, HttpHost, PageCache, StockArchives, TlsSetupFailure, TrustRoots,
    TrustRootsFailure,
};
use running_slot::{IndexProgress, PartitionOpener, RunningSlot};
use sha256::Sha256Digest;
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;
use update_core::{
    Channel, CheckOutcome, NotOffered, OfferedRelease, OpenRefusal, PayloadFacts, PieceSource,
    PieceStore, Reading, ReleaseFeed, RunningBuild, Session, StockHost, care_map,
    read_offered_release, run_blocking, try_needed_stock_firmware_hosts,
};

use crate::care_map_file::apply_care_map_and_clean_pieces;
use crate::check_stage::WalkStages;
use crate::join_causes;
use crate::served_body::ServedBody;
use crate::session_body::SessionBody;
use crate::{
    CheckReport, InvalidRelease, LocalFault, PayloadSession, Problem, SessionOpener,
    SessionReporter,
};

/// The name sent by updaterd to hosts as its `User-Agent`. It does not contain a device or
/// build, so that hosts cannot tell phones apart by it.
const USER_AGENT: &str = "updaterd";

/// Builds the platform TLS [`HttpHost`] using Android's trusted CA certificates. It blocks.
///
/// # Errors
///
/// Fails when the platform CA store cannot be read or the TLS client cannot be built.
pub fn connect_platform_host() -> Result<Arc<HttpHost>, StartFailure> {
    let roots = TrustRoots::of_platform().map_err(StartFailure::TrustRoots)?;
    Ok(Arc::new(
        HttpHost::new(USER_AGENT, roots).map_err(StartFailure::Tls)?,
    ))
}

/// The releases published for the running build in a GitHub repository, with the hosts that have
/// the files of these releases and the running slot, which holds the unchanged pieces.
pub struct PublishedReleases {
    host: Arc<dyn Host>,
    feed: GithubReleases,
    running: RunningBuild,
    running_slot: Arc<dyn PartitionOpener>,
    /// The last running-slot index, keyed by the offered payload's SHA-256 digest. Held across
    /// indexing so a concurrent check and open for the same payload share one pass over the
    /// partitions instead of hashing them twice.
    indexed_slot: AsyncMutex<Option<(Sha256Digest, Arc<RunningSlot>)>>,
    /// Held while a store of pieces opens. The opening of a payload whose open was dropped keeps
    /// running, and the store opened after it would otherwise be deleted by it.
    store_opening: Arc<Mutex<()>>,
}

/// Why the releases of a repository cannot be read.
#[derive(Debug)]
pub enum StartFailure {
    /// The certificate authorities of the platform cannot be read.
    TrustRoots(TrustRootsFailure),
    /// The TLS client cannot be built.
    Tls(TlsSetupFailure),
    /// The name of the repository does not make an address.
    Address(AddressError),
}

impl PublishedReleases {
    /// The releases for `running` published in `repository`, read over TLS with the certificate
    /// authorities of the platform, with the pages of the list of releases stored in `pages`.
    /// The partitions of the running slot, opened with `running_slot`, provide the pieces that
    /// they hold. It blocks.
    ///
    /// # Errors
    ///
    /// Fails when the certificate authorities cannot be read, the TLS client cannot be built, or
    /// the name of the repository does not make an address.
    pub fn connect(
        repository: &RepositoryName,
        running: RunningBuild,
        pages: PathBuf,
        running_slot: Arc<dyn PartitionOpener>,
    ) -> Result<Self, StartFailure> {
        let host = connect_platform_host()?;
        Self::connect_with_host(host, repository, running, pages, running_slot)
    }

    /// Like [`connect`](Self::connect), reusing an already-initialized [`HttpHost`].
    ///
    /// # Errors
    ///
    /// Fails when the name of the repository does not make an address.
    pub fn connect_with_host(
        host: Arc<HttpHost>,
        repository: &RepositoryName,
        running: RunningBuild,
        pages: PathBuf,
        running_slot: Arc<dyn PartitionOpener>,
    ) -> Result<Self, StartFailure> {
        let host: Arc<dyn Host> = host;
        let feed = GithubReleases::new(Arc::clone(&host), repository, Some(PageCache::new(pages)))
            .map_err(StartFailure::Address)?;
        Ok(Self {
            host,
            feed,
            running,
            running_slot,
            indexed_slot: AsyncMutex::new(None),
            store_opening: Arc::default(),
        })
    }

    /// The releases in `channel` for the running build. The download size of the offered release
    /// leaves out the pieces that the running slot holds, read and hashed for it. It reports the
    /// stages it reaches to `report`.
    ///
    /// # Errors
    ///
    /// Fails when the releases cannot be read; updaterd logs the cause.
    pub async fn check(
        &self,
        channel: Channel,
        report: &dyn CheckReport,
    ) -> Result<CheckOutcome, Problem> {
        let outcome = update_core::check(&self.feed, channel, &self.running, &WalkStages(report))
            .await
            .map_err(|failure| {
                log::warn!(
                    "the releases in the channel {channel} cannot be read: {}",
                    join_causes(&failure)
                );
                Problem::of_read(&failure, SystemTime::now())
            })?;
        let offered = outcome.offered().and_then(|judged| match &judged.reading {
            Reading::Offered { release, .. } => {
                Some((release.payload().sha256, Arc::clone(release.release())))
            }
            Reading::NotOffered(_) => None,
        });
        Ok(match offered {
            Some((payload, release)) => {
                let report_indexed = |progress: IndexProgress| report.report_stage(progress.into());
                let slot = self
                    .index_running_slot(payload, &release, Some(&report_indexed))
                    .await;
                outcome.with_offered_pieces_held(&|piece| RunningSlot::holds(&slot, piece))
            }
            None => outcome,
        })
    }

    /// Writes the care map of `tag` for `update_verifier` into `care_map_folder` and deletes any
    /// stored pieces under `pieces`, reading only the release manifest without indexing the
    /// running slot or contacting any stock firmware host.
    ///
    /// # Errors
    ///
    /// Fails when the release manifest cannot be read, the release is not offered, or the care
    /// map cannot be written.
    pub async fn report_applied(
        &self,
        tag: ReleaseTag,
        care_map_folder: &Path,
        pieces: &Path,
    ) -> Result<(), Problem> {
        report_applied_from_feed(&self.feed, &self.running, tag, care_map_folder, pieces).await
    }

    async fn index_running_slot(
        &self,
        payload: Sha256Digest,
        release: &Release,
        report: Option<&(dyn Fn(IndexProgress) + Sync)>,
    ) -> Arc<RunningSlot> {
        let mut indexed = self.indexed_slot.lock().await;
        if let Some((stored_payload, slot)) = indexed.as_ref()
            && *stored_payload == payload
        {
            return Arc::clone(slot);
        }
        let slot =
            Arc::new(RunningSlot::index(release, Arc::clone(&self.running_slot), report).await);
        *indexed = Some((payload, Arc::clone(&slot)));
        slot
    }

    fn build_piece_sources(
        &self,
        tag: &ReleaseTag,
        release: &Arc<Release>,
        running_slot: Arc<RunningSlot>,
        stock_folder: PathBuf,
        allowed_stock_hosts: BTreeSet<StockHost>,
    ) -> Result<Vec<Box<dyn PieceSource<HostProblem, Difference>>>, AddressError> {
        let stock_host: Arc<dyn Host> = Arc::new(AllowedHosts::new(
            Arc::clone(&self.host),
            allowed_stock_hosts,
        ));
        Ok(vec![
            Box::new(running_slot),
            Box::new(self.feed.build_assets(tag, release)),
            Box::new(GitBlobs::new(Arc::clone(&self.host), release)?),
            Box::new(StockArchives::new(stock_host, stock_folder, release)?),
        ])
    }
}

impl SessionOpener for PublishedReleases {
    type Offered = OfferedRelease;
    type Session = ReleaseSession;

    async fn read_offered_release(&self, tag: ReleaseTag) -> Result<OfferedRelease, Problem> {
        read_offered_from_feed(&self.feed, &self.running, tag).await
    }

    async fn open(
        &self,
        tag: ReleaseTag,
        offered: OfferedRelease,
        allowed_stock_hosts: BTreeSet<StockHost>,
        pieces: &Path,
        reporter: SessionReporter,
    ) -> Result<ReleaseSession, Problem> {
        let payload = offered.payload().sha256;
        let release = Arc::clone(offered.release());
        let running_slot = self.index_running_slot(payload, &release, None).await;
        let root = pieces.to_path_buf();
        let store_opening = Arc::clone(&self.store_opening);
        let (store, stock_folder) = run_blocking(move || {
            let opening = store_opening.lock().unwrap_or_else(PoisonError::into_inner);
            let opened = open_store(&root, payload);
            drop(opening);
            opened
        })
        .await
        .map_err(|failure| {
            log::error!("the store of the pieces fails: {}", join_causes(&failure));
            Problem::LocalFault(LocalFault::StorageFails)
        })?;
        let (store, needed_hosts) = {
            let release = Arc::clone(&release);
            let running_slot = Arc::clone(&running_slot);
            run_blocking(move || {
                let hosts = try_needed_stock_firmware_hosts(&release, |piece| {
                    if RunningSlot::holds(&running_slot, piece) {
                        return Ok(true);
                    }
                    store.holds(piece)
                });
                (store, hosts)
            })
            .await
        };
        let needed_hosts = needed_hosts.map_err(|error| {
            log::error!("the store of the pieces fails: {}", join_causes(&error));
            Problem::LocalFault(LocalFault::StorageFails)
        })?;
        if let Some(unconsented) = needed_hosts
            .into_iter()
            .find(|host| !allowed_stock_hosts.contains(host))
        {
            log::warn!(
                "refusing to open {tag} because stock firmware host {unconsented} was not approved"
            );
            return Err(Problem::HostConsentRequired(unconsented));
        }
        let sources = self
            .build_piece_sources(
                &tag,
                &release,
                running_slot,
                stock_folder,
                allowed_stock_hosts,
            )
            .map_err(|failure| {
                log::warn!(
                    "a file of the release does not have an address: {}",
                    join_causes(&failure)
                );
                Problem::ReleaseInvalid(InvalidRelease::Unreadable)
            })?;
        let (session, run) = Session::open(offered, store, sources, Arc::new(reporter));
        Ok(ReleaseSession {
            session: Arc::new(session),
            run: Some(tokio::spawn(run)),
            release,
        })
    }
}

async fn read_offered_from_feed<P>(
    feed: &impl ReleaseFeed<HostProblem, HostDifference, P>,
    running: &RunningBuild,
    tag: ReleaseTag,
) -> Result<OfferedRelease, Problem> {
    read_offered_release(feed, running, tag)
        .await
        .map_err(|refusal| {
            log_refusal(tag, &refusal);
            Problem::of_open(tag, refusal, SystemTime::now())
        })
}

async fn report_applied_from_feed<P>(
    feed: &impl ReleaseFeed<HostProblem, HostDifference, P>,
    running: &RunningBuild,
    tag: ReleaseTag,
    care_map_folder: &Path,
    pieces: &Path,
) -> Result<(), Problem> {
    let offered = read_offered_from_feed(feed, running, tag).await?;
    let care_map = care_map(offered.release()).map(<[u8]>::to_vec);
    apply_care_map_and_clean_pieces(
        care_map_folder.to_path_buf(),
        pieces.to_path_buf(),
        care_map,
    )
    .await
    .map_err(Problem::LocalFault)
}

/// The store of the pieces of `payload` in `root`, with the folder in which the stock sources
/// store their files.
fn open_store(root: &Path, payload: Sha256Digest) -> io::Result<(PieceStore, PathBuf)> {
    let store = PieceStore::open(root, payload)?;
    let stock_folder = store.create_scratch_dir()?;
    Ok((store, stock_folder))
}

fn log_refusal(tag: ReleaseTag, refusal: &OpenRefusal<HostProblem, HostDifference>) {
    match refusal {
        OpenRefusal::Read(failure) => {
            log::warn!("the release {tag} cannot be read: {}", join_causes(failure));
        }
        OpenRefusal::NotPublished => log::warn!("the release {tag} is not published"),
        OpenRefusal::NotOffered(NotOffered::Read { verdict, .. }) => {
            log::warn!("the release {tag} is not offered: {verdict:?}");
        }
        OpenRefusal::NotOffered(NotOffered::NewerFormat { format }) => {
            log::warn!("the release {tag} is in format {format}, newer than updaterd reads");
        }
        OpenRefusal::NotOffered(NotOffered::Invalid(invalid)) => {
            log::warn!("the release {tag} is invalid: {}", join_causes(invalid));
        }
    }
}

/// The session of the payload of a published release, with the task that runs it.
pub struct ReleaseSession {
    session: Arc<Session<HostProblem, Difference>>,
    run: Option<JoinHandle<()>>,
    release: Arc<Release>,
}

impl PayloadSession for ReleaseSession {
    type Body = ServedBody;

    fn build_body(&self, facts: &PayloadFacts) -> Arc<ServedBody> {
        Arc::new(ServedBody::release(SessionBody::new(
            Arc::downgrade(&self.session),
            facts.size,
        )))
    }

    fn care_map(&self) -> Option<&[u8]> {
        care_map(&self.release)
    }

    async fn end(&mut self) {
        self.session.close();
        if let Some(run) = self.run.take()
            && let Err(failure) = run.await
        {
            log::error!("the work of the session ended in a panic: {failure}");
        }
    }
}

impl StartFailure {
    /// The fault reported by updaterd for this failure.
    #[must_use]
    pub fn fault(&self) -> LocalFault {
        match self {
            Self::TrustRoots(_) => LocalFault::TrustedCertificatesUnreadable,
            Self::Tls(_) => LocalFault::TlsSetupFails,
            Self::Address(_) => LocalFault::NoReleaseRepository,
        }
    }
}

impl fmt::Display for StartFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TrustRoots(_) => "the certificate authorities of the platform cannot be read",
            Self::Tls(_) => "the TLS client cannot be built",
            Self::Address(_) => "the name of the repository does not make an address",
        })
    }
}

impl Error for StartFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::TrustRoots(source) => Some(source),
            Self::Tls(source) => Some(source),
            Self::Address(source) => Some(source),
        }
    }
}

#[cfg(test)]
#[path = "published_releases/tests.rs"]
mod tests;
