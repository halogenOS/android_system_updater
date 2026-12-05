// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Arc;

use binder::{BinderFeatures, ExceptionCode, Interface, LazyServiceGuard, Status, Strong};
use custom_updater::aidl::custom::updater::{
    Channel::Channel, CheckResult::CheckResult, IPayload::BnPayload, IPayload::IPayload,
    IPayloadListener::IPayloadListener, IUpdater::IUpdater, Problem::Problem,
};
use open_payload::{
    EndFailure, OpenPayload, PayloadEnder, PayloadListener, PayloadLocation, PayloadSetup,
    PublishedReleases,
};
use release::ReleaseTag;
use tokio::runtime::Handle;
use update_core::{DownloadProgress, PoisonTolerantMutex};

use crate::interface::{
    convert_channel_releases, convert_download_progress, convert_end_failure_to_status,
    convert_local_fault, convert_payload_location, convert_problem, read_channel,
};

pub(crate) struct UpdaterService {
    runtime: Handle,
    setup: Result<Arc<PayloadSetup<PublishedReleases>>, open_payload::LocalFault>,
    opened_last: PoisonTolerantMutex<Option<PayloadEnder>>,
}

impl UpdaterService {
    pub(crate) fn new(
        runtime: Handle,
        setup: Result<Arc<PayloadSetup<PublishedReleases>>, open_payload::LocalFault>,
    ) -> Self {
        Self {
            runtime,
            setup,
            opened_last: PoisonTolerantMutex::new(None),
        }
    }

    /// The releases in `channel` for the running build. It blocks, so it runs on a binder thread.
    pub(crate) fn check_channel(&self, channel: update_core::Channel) -> CheckResult {
        let setup = match &self.setup {
            Ok(setup) => setup,
            Err(fault) => {
                return CheckResult::Problem(Problem::LocalFault(convert_local_fault(*fault)));
            }
        };
        match self.runtime.block_on(setup.opener.check(channel)) {
            Ok(outcome) => CheckResult::Releases(convert_channel_releases(&outcome)),
            Err(failure) => CheckResult::Problem(convert_problem(&failure)),
        }
    }

    pub(crate) fn open(
        &self,
        tag: ReleaseTag,
        listener: Arc<dyn PayloadListener>,
    ) -> Result<OpenPayload, open_payload::LocalFault> {
        let setup = Arc::clone(self.setup.as_ref().map_err(|fault| *fault)?);
        Ok(self.opened_last.with(|opened_last| {
            let payload = OpenPayload::open(
                self.runtime.clone(),
                setup,
                tag,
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
    fn check(&self, channel: Channel) -> binder::Result<CheckResult> {
        Ok(self.check_channel(read_channel(channel)?))
    }

    fn openPayload(
        &self,
        tag: &str,
        listener: &Strong<dyn IPayloadListener>,
    ) -> binder::Result<Strong<dyn IPayload>> {
        let tag = tag
            .parse()
            .map_err(|_not_a_tag| Status::new_exception(ExceptionCode::ILLEGAL_ARGUMENT, None))?;
        let payload = match self.open(tag, Arc::new(BinderListener(listener.clone()))) {
            Ok(payload) => PayloadBinder::Open(payload),
            Err(fault) => {
                report(listener.onFailed(&Problem::LocalFault(convert_local_fault(fault))));
                PayloadBinder::FailedToOpen
            }
        };
        Ok(BnPayload::new_binder(payload, BinderFeatures::default()))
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
        log::warn!("the report cannot be delivered to the listener of the payload: {status:?}");
    }
}
