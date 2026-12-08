// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use byte_file::PartialFile;
use serde::{Deserialize, Serialize};
use update_core::PoisonTolerantMutex;

/// The pages of a list of releases, each stored with its entity tag, so that a page that did not
/// change is not sent again and does not count against the rate limit of the API.
pub struct PageCache {
    /// Locked while a page is stored, because every store of a page writes the same partial file.
    folder: PoisonTolerantMutex<PathBuf>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct StoredPage {
    pub(crate) entity_tag: String,
    pub(crate) body: String,
}

impl PageCache {
    /// The pages stored in `folder`.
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
            file.flush()?;
            file.commit()
        })
    }
}

fn build_page_path(folder: &Path, number: NonZeroUsize) -> PathBuf {
    folder.join(format!("page-{number}.json"))
}
