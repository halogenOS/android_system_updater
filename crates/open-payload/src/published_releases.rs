// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use release::{Release, ReleaseTag, RepositoryName};
use release_sources::{
    AddressError, Difference, GitBlobs, GithubReleases, Host, HostDifference, HostProblem,
    HttpHost, PageCache, StockArchives, TlsSetupFailure, TrustRoots, TrustRootsFailure,
};
use tokio::task::JoinHandle;
use update_core::{
    Channel, CheckOutcome, NotOffered, OfferedRelease, OpenRefusal, PayloadFacts, PieceSource,
    PieceStore, RunningBuild, Session, care_map, read_offered_release, run_blocking,
};

use crate::cause_chain::join_causes;
use crate::session_body::SessionBody;
use crate::{InvalidRelease, LocalFault, PayloadSession, Problem, SessionOpener, SessionReporter};

/// The name sent by updaterd to hosts as its `User-Agent`. It does not contain a device or
/// build, so that hosts cannot tell phones apart by it.
const USER_AGENT: &str = "updaterd";

/// The releases published for the running build in a GitHub repository, with the hosts that have
/// the files of these releases.
pub struct PublishedReleases {
    host: Arc<dyn Host>,
    feed: GithubReleases,
    running: RunningBuild,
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
    /// authorities of the platform, with the pages of the list of releases stored in `pages`. It
    /// blocks.
    ///
    /// # Errors
    ///
    /// Fails when the certificate authorities cannot be read, the TLS client cannot be built, or
    /// the name of the repository does not make an address.
    pub fn connect(
        repository: &RepositoryName,
        running: RunningBuild,
        pages: PathBuf,
    ) -> Result<Self, StartFailure> {
        let roots = TrustRoots::of_platform().map_err(StartFailure::TrustRoots)?;
        let host: Arc<dyn Host> =
            Arc::new(HttpHost::new(USER_AGENT, roots).map_err(StartFailure::Tls)?);
        let feed = GithubReleases::new(Arc::clone(&host), repository, Some(PageCache::new(pages)))
            .map_err(StartFailure::Address)?;
        Ok(Self {
            host,
            feed,
            running,
        })
    }

    /// The releases in `channel` for the running build.
    ///
    /// # Errors
    ///
    /// Fails when the releases cannot be read; updaterd logs the cause.
    pub async fn check(&self, channel: Channel) -> Result<CheckOutcome, Problem> {
        update_core::check(&self.feed, channel, &self.running)
            .await
            .map_err(|failure| {
                log::warn!(
                    "the releases in the channel {channel} cannot be read: {}",
                    join_causes(&failure)
                );
                Problem::of_read(&failure, SystemTime::now())
            })
    }

    fn build_piece_sources(
        &self,
        tag: &ReleaseTag,
        release: &Arc<Release>,
        stock_folder: PathBuf,
    ) -> Result<Vec<Box<dyn PieceSource<HostProblem, Difference>>>, AddressError> {
        Ok(vec![
            Box::new(self.feed.build_assets(tag, release)),
            Box::new(GitBlobs::new(Arc::clone(&self.host), release)?),
            Box::new(StockArchives::new(
                Arc::clone(&self.host),
                stock_folder,
                release,
            )?),
        ])
    }
}

impl SessionOpener for PublishedReleases {
    type Offered = OfferedRelease;
    type Session = ReleaseSession;

    async fn read_offered_release(&self, tag: ReleaseTag) -> Result<OfferedRelease, Problem> {
        read_offered_release(&self.feed, &self.running, tag)
            .await
            .map_err(|refusal| {
                log_refusal(tag, &refusal);
                Problem::of_open(tag, refusal, SystemTime::now())
            })
    }

    async fn open(
        &self,
        tag: ReleaseTag,
        offered: OfferedRelease,
        pieces: &Path,
        reporter: SessionReporter,
    ) -> Result<ReleaseSession, Problem> {
        let root = pieces.to_path_buf();
        let payload = offered.payload().sha256;
        let (store, stock_folder) = run_blocking(move || {
            let store = PieceStore::open(&root, payload)?;
            let stock_folder = store.create_scratch_dir()?;
            Ok::<_, io::Error>((store, stock_folder))
        })
        .await
        .map_err(|failure| {
            log::error!("the store of the pieces fails: {}", join_causes(&failure));
            Problem::LocalFault(LocalFault::StorageFails)
        })?;
        let release = Arc::clone(offered.release());
        let sources = self
            .build_piece_sources(&tag, &release, stock_folder)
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
    type Body = SessionBody;

    fn build_body(&self, facts: &PayloadFacts) -> Arc<SessionBody> {
        Arc::new(SessionBody::new(Arc::downgrade(&self.session), facts.size))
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
            Self::TrustRoots(_) | Self::Tls(_) => LocalFault::TlsSetupFails,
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
