// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use byte_file::PartialFile;
use serde::{Deserialize, Serialize};
use sha256::Sha256Digest;
use update_core::PoisonTolerantMutex;

const MANIFESTS_FOLDER: &str = "manifests";
const MANIFEST_SUFFIX: &str = ".json";

/// The pages of a list of releases, each stored with its entity tag, and the manifests of
/// published releases, each stored by its SHA-256 digest, so that unchanged pages and
/// already-fetched manifests are not downloaded again.
pub struct PageCache {
    /// Locked while files are written or pruned, because concurrent stores of the same path write
    /// the same partial file.
    folder: PoisonTolerantMutex<PathBuf>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct StoredPage {
    pub(crate) entity_tag: String,
    pub(crate) body: String,
}

impl PageCache {
    /// The pages and manifests stored in `folder`.
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder: PoisonTolerantMutex::new(folder),
        }
    }

    pub(crate) fn read_stored_page(&self, number: NonZeroUsize) -> Option<StoredPage> {
        let path = self.folder.with(|folder| build_page_path(folder, number));
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub(crate) fn store_page(&self, number: NonZeroUsize, page: &StoredPage) -> io::Result<()> {
        self.folder.with(|folder| {
            fs::create_dir_all(folder.as_path())?;
            let mut file = PartialFile::create(&build_page_path(folder, number))?;
            serde_json::to_writer(&mut file, page).map_err(io::Error::other)?;
            file.commit()
        })
    }

    pub(crate) fn read_stored_manifest(&self, digest: Sha256Digest, limit: u64) -> Option<String> {
        let path = self
            .folder
            .with(|folder| build_manifest_path(folder, digest));
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                log::warn!("stored manifest {digest} could not be opened: {error}");
                return None;
            }
        };
        let mut bytes = Vec::new();
        if let Err(error) = file.take(limit.saturating_add(1)).read_to_end(&mut bytes) {
            log::warn!("stored manifest {digest} could not be read: {error}");
            return None;
        }
        if byte_io::to_len(bytes.len()) > limit {
            log::warn!("stored manifest {digest} exceeds the size limit; removing it");
            remove_corrupt_manifest(&path);
            return None;
        }
        if Sha256Digest::of(&bytes) != digest {
            log::warn!("stored manifest {digest} failed digest verification; removing it");
            remove_corrupt_manifest(&path);
            return None;
        }
        match String::from_utf8(bytes) {
            Ok(text) => Some(text),
            Err(error) => {
                log::warn!("stored manifest {digest} is not UTF-8 ({error}); removing it");
                remove_corrupt_manifest(&path);
                None
            }
        }
    }

    pub(crate) fn store_manifest(&self, digest: Sha256Digest, bytes: &[u8]) -> io::Result<()> {
        self.folder.with(|folder| {
            let path = build_manifest_path(folder, digest);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = PartialFile::create(&path)?;
            file.write_all(bytes)?;
            file.commit()
        })
    }

    pub(crate) fn prune_manifests(&self, keep: &BTreeSet<Sha256Digest>) {
        self.folder.with(|folder| {
            let dir = folder.join(MANIFESTS_FOLDER);
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return,
                Err(error) => {
                    log::warn!("manifest cache directory could not be read: {error}");
                    return;
                }
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let keep_entry = name
                    .to_str()
                    .and_then(|text| text.strip_suffix(MANIFEST_SUFFIX))
                    .and_then(|hex| hex.parse::<Sha256Digest>().ok())
                    .is_some_and(|digest| keep.contains(&digest));
                if !keep_entry
                    && entry.file_type().is_ok_and(|kind| kind.is_file())
                    && let Err(error) = fs::remove_file(entry.path())
                    && error.kind() != io::ErrorKind::NotFound
                {
                    log::warn!(
                        "stale cached manifest {} could not be removed: {error}",
                        entry.path().display()
                    );
                }
            }
        });
    }
}

fn remove_corrupt_manifest(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        log::warn!(
            "corrupt cached manifest {} could not be removed: {error}",
            path.display()
        );
    }
}

fn build_page_path(folder: &Path, number: NonZeroUsize) -> PathBuf {
    folder.join(format!("page-{number}.json"))
}

fn build_manifest_path(folder: &Path, digest: Sha256Digest) -> PathBuf {
    folder
        .join(MANIFESTS_FOLDER)
        .join(format!("{digest}{MANIFEST_SUFFIX}"))
}
