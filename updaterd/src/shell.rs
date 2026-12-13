// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! `cmd custom.updater.IUpdater`, compiled only into debuggable builds: `check <channel>` shows
//! each stage that a check reaches and what it finds, and `open <tag>` opens the payload of a
//! release, shows the arguments of `update_engine_client` that apply it and leaves it open until
//! the input of the command ends. The input line `applied` reports the payload applied before
//! the input ends.

use std::collections::BTreeSet;
use std::ffi::CStr;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::panic;
use std::sync::{Arc, mpsc};
use std::thread;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use binder::StatusCode;
use custom_updater::aidl::custom::updater::Problem::Problem;
use open_payload::{CheckReport, CheckStage, OpenPayload, PayloadListener, PayloadLocation};
use release::ReleaseTag;
use update_core::{Channel, DownloadProgress, StockHost};

use crate::interface::convert_problem;
use crate::service::UpdaterService;

const APPLIED_LINE: &str = "applied";

enum Command {
    Check(Channel),
    Open {
        tag: ReleaseTag,
        allowed_stock_hosts: BTreeSet<StockHost>,
    },
}

pub(crate) fn run(
    service: &UpdaterService,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    args: &[&CStr],
) -> Result<(), StatusCode> {
    let Some(command) = read_command(args) else {
        let _unseen_without_stderr = write_usage(stderr);
        return Err(StatusCode::BAD_VALUE);
    };
    let written = match command {
        Command::Check(channel) => check(service, channel, stdout),
        Command::Open {
            tag,
            allowed_stock_hosts,
        } => open(service, tag, allowed_stock_hosts, stdin, stdout),
    };
    written.map_err(|_output_gone| StatusCode::DEAD_OBJECT)
}

fn read_command(args: &[&CStr]) -> Option<Command> {
    let words: Vec<&str> = args
        .iter()
        .map(|arg| arg.to_str().ok())
        .collect::<Option<_>>()?;
    match words.as_slice() {
        ["check", channel] => channel.parse().ok().map(Command::Check),
        ["open", tag, hosts @ ..] => tag.parse().ok().map(|tag| Command::Open {
            tag,
            allowed_stock_hosts: StockHost::parse_set(hosts.iter().copied()),
        }),
        _ => None,
    }
}

fn write_usage(out: &mut dyn Write) -> io::Result<()> {
    let channels: Vec<_> = Channel::ALL.iter().map(Channel::to_string).collect();
    writeln!(out, "usage: check {}", channels.join("|"))?;
    writeln!(out, "       open <release tag> [allowed stock host]...")
}

/// Runs the check on its own thread and shows each stage as the check reaches it, then what the
/// check found.
fn check(service: &UpdaterService, channel: Channel, stdout: &mut dyn Write) -> io::Result<()> {
    let (reached, reaching) = mpsc::channel();
    thread::scope(|scope| {
        let checking =
            scope.spawn(move || service.check_channel(channel, &ShellCheckReport(reached)));
        for stage in reaching {
            writeln!(stdout, "{stage:?}")?;
            stdout.flush()?;
        }
        let found = checking
            .join()
            .unwrap_or_else(|panicked| panic::resume_unwind(panicked));
        writeln!(stdout, "{found:#?}")
    })
}

struct ShellCheckReport(mpsc::Sender<CheckStage>);

impl CheckReport for ShellCheckReport {
    fn report_stage(&self, stage: CheckStage) {
        if let Err(unshown) = self.0.send(stage) {
            log::info!("the shell ended before the stage {:?} was shown", unshown.0);
        }
    }
}

enum Heard {
    Ready(PayloadLocation),
    Retrying(Problem, u32),
    Failed(Problem),
}

fn open(
    service: &UpdaterService,
    tag: ReleaseTag,
    allowed_stock_hosts: BTreeSet<StockHost>,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
) -> io::Result<()> {
    let (heard, hearing) = mpsc::channel();
    let payload = match service.open(tag, allowed_stock_hosts, Arc::new(ShellListener(heard))) {
        Ok(payload) => payload,
        Err(fault) => return writeln!(stdout, "failed: {fault:?}"),
    };
    let location = loop {
        match hearing.recv() {
            Ok(Heard::Retrying(problem, failed_tries)) => {
                writeln!(
                    stdout,
                    "fetching again after {failed_tries} failed tries: {problem:?}"
                )?;
            }
            Ok(Heard::Failed(problem)) => return writeln!(stdout, "failed: {problem:#?}"),
            Ok(Heard::Ready(location)) => break location,
            Err(_closed_before_ready) => {
                return writeln!(
                    stdout,
                    "closed before it was ready, because another payload was opened"
                );
            }
        }
    };
    write_update_engine_client(stdout, &location)?;
    writeln!(
        stdout,
        "updaterd downloads {} of the {} bytes of the payload.",
        location.download_bytes, location.size
    )?;
    writeln!(
        stdout,
        "updaterd leaves the payload open until the input of this command ends. Enter \
         {APPLIED_LINE} once update_engine_client reports UPDATED_NEED_REBOOT."
    )?;
    stdout.flush()?;
    wait_for_applied(&payload, stdin, stdout)
}

fn wait_for_applied(
    payload: &OpenPayload,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
) -> io::Result<()> {
    for line in BufReader::new(stdin).lines() {
        if line? == APPLIED_LINE {
            return match payload.applied() {
                Ok(()) => writeln!(
                    stdout,
                    "applied: updaterd wrote the care map and deleted the pieces"
                ),
                Err(failure) => writeln!(stdout, "not applied: {failure:?}"),
            };
        }
    }
    payload.close();
    Ok(())
}

fn write_update_engine_client(
    stdout: &mut dyn Write,
    location: &PayloadLocation,
) -> io::Result<()> {
    let mut headers = vec![
        format!("FILE_HASH={}", STANDARD.encode(location.sha256.as_bytes())),
        format!("FILE_SIZE={}", location.size),
        format!("METADATA_SIZE={}", location.metadata_size),
        format!("AUTHORIZATION={}", location.token.authorization()),
        format!("DOWNLOAD_RETRY={}", location.download_retries),
    ];
    if let Some(metadata_hash) = location.metadata_hash {
        headers.push(format!(
            "METADATA_HASH={}",
            STANDARD.encode(metadata_hash.as_bytes())
        ));
    }
    writeln!(
        stdout,
        "update_engine_client --update --follow --payload={} --size={} --headers=\"{}\"",
        location.url,
        location.size,
        headers.join("\n")
    )
}

struct ShellListener(mpsc::Sender<Heard>);

impl ShellListener {
    fn hear(&self, event: Heard) {
        let _shell_gone = self.0.send(event);
    }
}

impl PayloadListener for ShellListener {
    fn on_ready(&self, location: &PayloadLocation) {
        self.hear(Heard::Ready(location.clone()));
    }

    fn on_retrying(&self, retried: &open_payload::Problem, failed_tries: u32) {
        self.hear(Heard::Retrying(convert_problem(retried), failed_tries));
    }

    /// The command shows the bytes to download with the location, and reads no report after it.
    fn on_progress(&self, _shown_with_the_location: DownloadProgress) {}

    fn on_failed(&self, failure: &open_payload::Problem) {
        self.hear(Heard::Failed(convert_problem(failure)));
    }
}
