// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use byte_file::{FileAccess, PartialFile, remove_if_present};
use update_core::{PieceStore, run_blocking};

use crate::{LocalFault, join_causes};

/// The name of the care map read by `update_verifier` from the care map folder
/// (`bootable/recovery/update_verifier/update_verifier.cpp:71`).
const CARE_MAP_NAME: &str = "care_map.pb";

/// The mode of a written care map: updaterd writes it, and the group of the care map folder reads
/// it, as `update_verifier` reads `/data/ota_package` through the group `cache`.
const CARE_MAP_MODE: u32 = 0o640;

/// Makes `care_map` the care map in `folder` read by `update_verifier` on the first boot of the new
/// slot, or deletes the care map without a new one, so that the folder does not contain the care
/// map of another build. A missing care map makes `update_verifier` skip its check, and the care
/// map of another build makes it fail (`update_verifier.cpp:360-366`). A failed check blocks the
/// first boot of the new slot.
///
/// # Errors
///
/// Fails when the folder cannot be read, or the file cannot be written, moved or deleted. A
/// failed write leaves the care map as it was.
pub(crate) fn set_care_map(folder: &Path, care_map: Option<&[u8]>) -> io::Result<()> {
    let target = folder.join(CARE_MAP_NAME);
    let Some(bytes) = care_map else {
        return remove_if_present(&target);
    };
    let access = FileAccess {
        mode: CARE_MAP_MODE,
        group: fs::metadata(folder)?.gid(),
    };
    let mut file = PartialFile::create_with_access(&target, access)?;
    file.write_all(bytes)?;
    file.commit()
}

/// Writes `care_map` for `update_verifier` into `care_map_folder` and removes any stored payload
/// pieces under `pieces`. A piece deletion error is logged and does not hide the care map result.
pub(crate) async fn apply_care_map_and_clean_pieces(
    care_map_folder: PathBuf,
    pieces: PathBuf,
    care_map: Option<Vec<u8>>,
) -> Result<(), LocalFault> {
    let written = run_blocking(move || set_care_map(&care_map_folder, care_map.as_deref())).await;
    if let Err(failure) = run_blocking(move || PieceStore::delete_all(&pieces)).await {
        log::error!(
            "the pieces of the applied payload cannot be deleted, so they are deleted when \
             the next payload is opened: {}",
            join_causes(&failure)
        );
    }
    written.map_err(|failure: io::Error| {
        log::error!("the care map cannot be written: {}", join_causes(&failure));
        LocalFault::StorageFails
    })
}

#[cfg(test)]
pub(crate) fn read_care_map_in(folder: &Path) -> io::Result<Vec<u8>> {
    fs::read(folder.join(CARE_MAP_NAME))
}
