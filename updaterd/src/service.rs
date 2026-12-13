// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::sync::Arc;

use binder::{BinderFeatures, ExceptionCode, Interface, LazyServiceGuard, Status, Strong};
use custom_updater::aidl::custom::updater::{
    Channel::Channel, CheckResult::CheckResult, ICheckListener::ICheckListener,
    IPayload::BnPayload, IPayload::IPayload, IPayloadListener::IPayloadListener,
    IUpdater::IUpdater, IUrlInspectListener::IUrlInspectListener, IUrlInspection::BnUrlInspection,
    IUrlInspection::IUrlInspection, Problem::Problem, UrlInspectResult::UrlInspectResult,
};
use open_payload::{
    CheckReport, CheckStage, EndFailure, LocalFault, OpenPayload, PayloadEnder, PayloadListener,
    PayloadLocation, RemoteUrlRequest,
};
use release::ReleaseTag;
use sha256::Sha256Digest;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use update_core::{DownloadProgress, PoisonTolerantMutex, StockHost};

use crate::interface::{
    convert_channel_releases, convert_download_progress, convert_end_failure_to_status,
    convert_local_fault, convert_payload_location, convert_problem, convert_to_listener_count,
    convert_url_inspect_result, read_channel,
};
use crate::updater::LazySetup;

#[derive(Clone)]
struct InspectionCancel(Arc<PoisonTolerantMutex<Option<oneshot::Sender<()>>>>);

impl InspectionCancel {
    fn new(sender: oneshot::Sender<()>) -> Self {
        Self(Arc::new(PoisonTolerantMutex::new(Some(sender))))
    }

    fn cancel(&self) {
        if let Some(sender) = self.0.with(Option::take) {
            let _already_finished = sender.send(());
        }
    }
}

pub(crate) struct UpdaterService {
    runtime: Handle,
    setup: Arc<LazySetup>,
    opened_last: PoisonTolerantMutex<Option<PayloadEnder>>,
    inspecting_last: PoisonTolerantMutex<Option<InspectionCancel>>,
}

impl UpdaterService {
    pub(crate) fn new(runtime: Handle, setup: LazySetup) -> Self {
        Self {
            runtime,
            setup: Arc::new(setup),
            opened_last: PoisonTolerantMutex::new(None),
            inspecting_last: PoisonTolerantMutex::new(None),
        }
    }

    /// The releases in `channel` for the running build, with each stage that the check reaches
    /// reported to `report`. It blocks, so it runs on a binder thread.
    pub(crate) fn check_channel(
        &self,
        channel: update_core::Channel,
        report: &dyn CheckReport,
    ) -> CheckResult {
        self.runtime.block_on(async {
            let setup = match self.setup.read().await {
                Ok(setup) => setup,
                Err(fault) => {
                    return CheckResult::Problem(Problem::LocalFault(convert_local_fault(fault)));
                }
            };
            match setup.opener.check(channel, report).await {
                Ok(outcome) => CheckResult::Releases(convert_channel_releases(&outcome)),
                Err(failure) => CheckResult::Problem(convert_problem(&failure)),
            }
        })
    }

    pub(crate) fn open(
        &self,
        tag: ReleaseTag,
        allowed_stock_hosts: BTreeSet<StockHost>,
        listener: Arc<dyn PayloadListener>,
    ) -> Result<OpenPayload, LocalFault> {
        let setup = Arc::clone(self.runtime.block_on(self.setup.read())?);
        Ok(self.opened_last.with(|opened_last| {
            let payload = OpenPayload::open(
                self.runtime.clone(),
                setup,
                tag,
                allowed_stock_hosts,
                listener,
                opened_last.take(),
                LazyServiceGuard::new(),
            );
            *opened_last = Some(payload.ender());
            payload
        }))
    }

    pub(crate) fn report_applied(&self, tag: ReleaseTag) -> Result<(), open_payload::Problem> {
        self.runtime.block_on(async {
            let previous = self.opened_last.with(Option::take);
            if let Some(previous) = previous {
                previous.close().await;
            }
            let setup = self
                .setup
                .read()
                .await
                .map_err(open_payload::Problem::LocalFault)?;
            setup
                .opener
                .report_applied(tag, &setup.care_map_folder, &setup.pieces)
                .await
        })
    }

    fn start_inspect_url(
        &self,
        url: String,
        accepted_cert_der: Option<Vec<u8>>,
        listener: Strong<dyn IUrlInspectListener>,
    ) -> InspectionCancel {
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let handle = InspectionCancel::new(cancel_tx);
        self.inspecting_last.with(|previous| {
            if let Some(older) = previous.replace(handle.clone()) {
                older.cancel();
            }
        });
        let setup = Arc::clone(&self.setup);
        let guard = LazyServiceGuard::new();
        let _runs_until_finished_or_cancelled = self.runtime.spawn(async move {
            let _keep_alive = guard;
            let inspect = async {
                let remote = match setup.read_remote().await {
                    Ok(remote) => remote,
                    Err(fault) => {
                        return UrlInspectResult::Problem(Problem::LocalFault(
                            convert_local_fault(fault),
                        ));
                    }
                };
                match remote.inspect_url(&url, accepted_cert_der.as_deref()).await {
                    Ok(result) => convert_url_inspect_result(result),
                    Err(fault) => {
                        UrlInspectResult::Problem(Problem::LocalFault(convert_local_fault(fault)))
                    }
                }
            };
            tokio::select! {
                biased;
                _ = cancel_rx => report(listener.onCancelled()),
                result = inspect => report(listener.onResult(&result)),
            }
        });
        handle
    }

    pub(crate) fn open_url(
        &self,
        url: String,
        accepted_cert_der: Option<Vec<u8>>,
        expected_file_hash: Sha256Digest,
        listener: Arc<dyn PayloadListener>,
    ) -> Result<OpenPayload, LocalFault> {
        let remote = Arc::clone(self.runtime.block_on(self.setup.read_remote())?);
        Ok(self.opened_last.with(|opened_last| {
            let payload = remote.open_url_payload(
                self.runtime.clone(),
                RemoteUrlRequest {
                    url,
                    accepted_cert_der,
                    expected_file_hash,
                },
                listener,
                opened_last.take(),
                LazyServiceGuard::new(),
            );
            *opened_last = Some(payload.ender());
            payload
        }))
    }
}

impl Interface for UpdaterService {
    #[cfg(debuggable)]
    fn shell_command(
        &self,
        stdin: &mut dyn std::io::Read,
        stdout: &mut dyn std::io::Write,
        stderr: &mut dyn std::io::Write,
        args: &[&std::ffi::CStr],
    ) -> Result<(), binder::StatusCode> {
        crate::shell::run(self, stdin, stdout, stderr, args)
    }
}

impl IUpdater for UpdaterService {
    fn check(
        &self,
        channel: Channel,
        listener: &Strong<dyn ICheckListener>,
    ) -> binder::Result<CheckResult> {
        Ok(self.check_channel(
            read_channel(channel)?,
            &BinderCheckListener(listener.clone()),
        ))
    }

    fn openPayload(
        &self,
        tag: &str,
        allowed_stock_hosts: &[String],
        listener: &Strong<dyn IPayloadListener>,
    ) -> binder::Result<Strong<dyn IPayload>> {
        let tag = tag
            .parse()
            .map_err(|_not_a_tag| Status::new_exception(ExceptionCode::ILLEGAL_ARGUMENT, None))?;
        let allowed_stock_hosts =
            StockHost::parse_set(allowed_stock_hosts.iter().map(String::as_str));
        let payload = match self.open(
            tag,
            allowed_stock_hosts,
            Arc::new(BinderListener(listener.clone())),
        ) {
            Ok(payload) => PayloadBinder::Open(payload),
            Err(fault) => {
                report(listener.onFailed(&Problem::LocalFault(convert_local_fault(fault))));
                PayloadBinder::FailedToOpen
            }
        };
        Ok(BnPayload::new_binder(payload, BinderFeatures::default()))
    }

    fn reportApplied(&self, tag: &str) -> binder::Result<()> {
        let tag = tag
            .parse()
            .map_err(|_not_a_tag| Status::new_exception(ExceptionCode::ILLEGAL_ARGUMENT, None))?;
        self.report_applied(tag).map_err(|problem| match problem {
            open_payload::Problem::LocalFault(fault) => {
                Status::new_service_specific_error(i32::from(convert_local_fault(fault).0), None)
            }
            _ => Status::new_exception(ExceptionCode::ILLEGAL_STATE, None),
        })
    }

    fn inspectUrl(
        &self,
        url: &str,
        accepted_cert_der: &[u8],
        listener: &Strong<dyn IUrlInspectListener>,
    ) -> binder::Result<Strong<dyn IUrlInspection>> {
        let accepted_cert = (!accepted_cert_der.is_empty()).then(|| accepted_cert_der.to_vec());
        let cancel = self.start_inspect_url(url.to_owned(), accepted_cert, listener.clone());
        Ok(BnUrlInspection::new_binder(
            UrlInspectionBinder(cancel),
            BinderFeatures::default(),
        ))
    }

    fn openUrlPayload(
        &self,
        url: &str,
        accepted_cert_der: &[u8],
        expected_file_hash: &[u8],
        listener: &Strong<dyn IPayloadListener>,
    ) -> binder::Result<Strong<dyn IPayload>> {
        let hash_bytes: [u8; 32] = expected_file_hash
            .try_into()
            .map_err(|_| Status::new_exception(ExceptionCode::ILLEGAL_ARGUMENT, None))?;
        let expected_hash = Sha256Digest::from(hash_bytes);
        let accepted_cert = (!accepted_cert_der.is_empty()).then(|| accepted_cert_der.to_vec());
        let payload = match self.open_url(
            url.to_owned(),
            accepted_cert,
            expected_hash,
            Arc::new(BinderListener(listener.clone())),
        ) {
            Ok(payload) => PayloadBinder::Open(payload),
            Err(fault) => {
                report(listener.onFailed(&Problem::LocalFault(convert_local_fault(fault))));
                PayloadBinder::FailedToOpen
            }
        };
        Ok(BnPayload::new_binder(payload, BinderFeatures::default()))
    }
}

struct UrlInspectionBinder(InspectionCancel);

impl Drop for UrlInspectionBinder {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Interface for UrlInspectionBinder {}

impl IUrlInspection for UrlInspectionBinder {
    fn cancel(&self) -> binder::Result<()> {
        self.0.cancel();
        Ok(())
    }
}

enum PayloadBinder {
    Open(OpenPayload),
    FailedToOpen,
}

impl Interface for PayloadBinder {}

impl IPayload for PayloadBinder {
    fn close(&self) -> binder::Result<()> {
        match self {
            Self::Open(payload) => payload.close(),
            Self::FailedToOpen => {}
        }
        Ok(())
    }

    fn applied(&self) -> binder::Result<()> {
        match self {
            Self::Open(payload) => payload.applied(),
            Self::FailedToOpen => Err(EndFailure::NotServing),
        }
        .map_err(convert_end_failure_to_status)
    }
}

struct BinderCheckListener(Strong<dyn ICheckListener>);

impl CheckReport for BinderCheckListener {
    fn report_stage(&self, stage: CheckStage) {
        match stage {
            CheckStage::ListingReleases { host, page } => {
                if let Some(page) = convert_to_listener_count(page.get()) {
                    report(self.0.onListingReleases(&host, page));
                }
            }
            CheckStage::ReadingRelease(tag) => {
                report(self.0.onReadingRelease(&tag.to_string()));
            }
            CheckStage::IndexingRunningSlot { indexed, total } => {
                if let (Some(indexed), Some(total)) = (
                    convert_to_listener_count(indexed),
                    convert_to_listener_count(total),
                ) {
                    report(self.0.onIndexingRunningSlot(indexed, total));
                }
            }
        }
    }
}

struct BinderListener(Strong<dyn IPayloadListener>);

impl PayloadListener for BinderListener {
    fn on_ready(&self, location: &PayloadLocation) {
        report(self.0.onReady(&convert_payload_location(location)));
    }

    fn on_retrying(&self, retried: &open_payload::Problem, failed_tries: u32) {
        report(
            self.0
                .onRetrying(&convert_problem(retried), i64::from(failed_tries)),
        );
    }

    fn on_progress(&self, progress: DownloadProgress) {
        match convert_download_progress(progress) {
            Ok((downloaded, total)) => report(self.0.onProgress(downloaded, total)),
            Err(invalid) => log::warn!(
                "the download progress of the payload is beyond the interface: {invalid:?}"
            ),
        }
    }

    fn on_failed(&self, failure: &open_payload::Problem) {
        report(self.0.onFailed(&convert_problem(failure)));
    }
}

/// Logs a report that cannot be delivered to a listener because the app that registered the
/// listener has ended.
fn report(delivered: binder::Result<()>) {
    if let Err(status) = delivered {
        log::warn!("the report cannot be delivered to the listener of the app: {status:?}");
    }
}
